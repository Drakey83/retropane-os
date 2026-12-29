"""The dock relay's script, old and new, run against a made-up port and a loopback web server.
No real port, no internet: the two radar services' addresses are sent to 127.0.0.1.

A relay is swapped apart from the OS, so each must work with the other's
older half (R159): an old OS with the new relay, a new OS with the old one,
the weather service covering the view, not covering it, and down; and the
old relay started again on the new files (the way back).

    python -I tools/relay/relay_pair.py <old revision> <new revision, or 'staged'>

It exits 1 if a pair differs from the old relay with the old OS where it
must not, or if the new relay tells a service a name of the owner's."""
import datetime, http.server, json, pathlib, re, subprocess, sys, tempfile, threading, time

REPO = pathlib.Path(__file__).resolve().parents[2]
D = pathlib.Path(tempfile.mkdtemp(prefix="relay-pair-"))
DATA = REPO / "shell/weather/tests/data"
SAMPLE = (DATA / "mrms-made-up.grib2.gz").read_bytes()
TILE = (DATA / "rainviewer-7-29-52.png").read_bytes()


def git(rev, path):
    rev = "" if rev == "staged" else rev
    p = subprocess.run(["git", "-C", str(REPO), "show", f"{rev}:{path}"], capture_output=True, check=True)
    return p.stdout.decode().replace("\r", "")


log, lost, mode = [], [], {"mrms": "ok"}
now = int(time.time())
new = now - now % 120 - 120
times = [new - 120 * k for k in range(66)][::-1]


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        log.append((self.path, self.headers.get("User-Agent")))
        code, b = 404, b""
        if self.path.startswith("/mrms/"):
            if mode["mrms"] != "ok":
                code = 503
            elif "list-type" in self.path:
                day = re.search(r"prefix=[^&]*/(\d{8})", self.path)[1]
                after = self.path.split("start-after=")[1]
                ks = [datetime.datetime.fromtimestamp(t, datetime.timezone.utc) for t in times]
                ks = [f"CONUS/PrecipRate_00.00/{t:%Y%m%d}/MRMS_PrecipRate_00.00_{t:%Y%m%d-%H%M%S}.grib2.gz" for t in ks]
                code, b = 200, "".join(f"<Key>{k}</Key>" for k in ks if f"/{day}/" in k and k > after).encode()
            else:
                code, b = 200, SAMPLE
        elif self.path == "/rv/public/weather-maps.json":
            past = [{"time": now - now % 600 - 600 * k, "path": f"/v2/radar/{k}"} for k in range(13)][::-1]
            code, b = 200, json.dumps({"host": f"http://127.0.0.1:{PORT}/rvt", "radar": {"past": past}}).encode()
        elif self.path.startswith("/rvt/v2/radar/0/") and mode["mrms"] == "a tile lost" and not lost:
            lost.append(self.path)
            code = 503
        elif self.path.startswith("/rvt/"):
            code, b = 200, TILE
        self.send_response(code)
        self.send_header("Content-Length", str(len(b)))
        if self.path.endswith(".json"):
            self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b)


# (its own queue of 5 dropped some of a list's 117 tiles asked at once)
http.server.ThreadingHTTPServer.request_queue_size = 256
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
PORT = srv.server_port
threading.Thread(target=srv.serve_forever, daemon=True).start()

PORTCS = r"""
using System; using System.Collections.Generic; using System.IO; using System.Text;
public class FakePort { public bool DtrEnable, RtsEnable; public int ReadTimeout; public string NewLine;
 Queue<string> q = new Queue<string>(); public MemoryStream Out = new MemoryStream(); public List<long> Marks = new List<long>();
 public FakePort(string f) { foreach (string l in File.ReadAllLines(f)) q.Enqueue(l); }
 public void Open() {} public void Close() {} public void Dispose() {}
 public string ReadLine() { Marks.Add(Out.Length); return q.Count > 0 ? q.Dequeue() : "RPL LOG"; }
 public void Write(byte[] b, int a, int n) { Out.Write(b, a, n); }
 public int Read(byte[] b, int a, int n) { throw new IOException("none"); } }
"""


def script(rev, d, files):
    src = git(rev, "xtask/src/usb.rs")
    a = src.index('r#"$sp.DtrEnable', src.index("fn relay_script(")) + 3
    s = src[a : src.index('"#', a)]
    for path in ("tools/maps/RpRain.cs", "tools/maps/RpMrms.cs", "tools/relay/RpTrim.cs"):
        f = path.split("/")[-1]
        try:
            c = git(files, path)
        except subprocess.CalledProcessError:
            continue
        c = c.replace("https://noaa-mrms-pds.s3.amazonaws.com/", f"http://127.0.0.1:{PORT}/mrms/")
        (d / f).write_text(c, encoding="utf-8")
    v = dict(canned="$false", key=d / "nokey", store=d / "settings.bin", pack=d / "nopack", data=DATA, maps=d, root_dir=d,
             rain_cs=d / "RpRain.cs", mrms_cs=d / "RpMrms.cs", trim_cs=d / "RpTrim.cs", cover_fns="", VID_PID="VID_0000")

    def sub(m):
        return m[0][0] if m[0] in ("{{", "}}") else str(v.get(m[0][1:-1], "0"))

    s = re.sub(r"\{\{|\}\}|\{[A-Za-z_0-9]+\}", sub, s)
    s = s.replace("https://api.rainviewer.com", f"http://127.0.0.1:{PORT}/rv")
    head = (f"$ErrorActionPreference='Stop'\n$ProgressPreference='SilentlyContinue'\nAdd-Type -Path '{d / 'FakePort.cs'}'\n"
            f"$port='FAKE'\n$sp = New-Object FakePort '{d / 'ask.txt'}'\nfunction Open-Port {{ }}\n")
    tail = f"\n[IO.File]::WriteAllBytes('{d / 'out.bin'}', $sp.Out.ToArray())\n[IO.File]::WriteAllText('{d / 'marks.txt'}', ($sp.Marks -join ' '))\n"
    return head + s + tail


def run(name, rev, asks, mrms="ok", files=None):
    d = D / name
    d.mkdir(exist_ok=True)
    mode["mrms"] = mrms
    log.clear()
    (d / "FakePort.cs").write_text(PORTCS)
    (d / "settings.bin").write_bytes(b"S" * 100)
    (d / "ask.txt").write_text("\n".join(asks))
    (d / "r.ps1").write_text(script(rev, d, files or rev), encoding="utf-8-sig")
    t = time.time()
    p = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(d / "r.ps1")],
                       capture_output=True, timeout=300)
    said = p.stdout.decode(errors="replace") + p.stderr.decode(errors="replace")
    (d / "said.txt").write_text(said, encoding="utf-8")
    out = (d / "out.bin").read_bytes()
    marks = [int(x) for x in (d / "marks.txt").read_text().split()]
    ans = []
    for a, b in zip(marks, marks[1:]):
        h, _, body = out[a:b].partition(b"\n")
        ans.append((h.decode(), body))
    print(f"\n== {name}  ({rev}, MRMS {mrms}, {time.time() - t:.0f} s)")
    for q, (h, b) in zip(asks, ans):
        print(f"  {q:32} -> {h} | {b[:50] if len(b) < 400 else b[:4]}")
    for l in said.splitlines():
        if l.startswith(("RADAR", "RAIN", "REFUSED", "LOADER")) or "rror" in l:
            print("     says", l[:160])
    paths = [x for x, _ in log]
    print("     asked:", sum("list-type" in x for x in paths), "MRMS lists,", sum("/mrms/CONUS" in x for x in paths),
          "MRMS files,", sum("/rvt/" in x for x in paths), "RainViewer tiles")
    print("     MRMS addresses:", sorted({re.sub(r"\d{8}(-\d{6})?", "<time>", x) for x in paths if x.startswith("/mrms")}))
    print("     names given:", sorted({str(u) for _, u in log}))
    return ans


OLD, NEW = sys.argv[1], sys.argv[2]
SEA, MEX = "7 19 43 145 206", "7 27 55 0 100"
oldos = ["RPNET PING", "RPNET LOAD", "RPNET FRAMES", f"RPNET RAIN 12 {SEA}", f"RPNET RAIN 0 {SEA}"]


def newos(v):
    return ["RPNET PING", "RPNET LOAD", f"RPNET FRAMES {v}", f"RPNET RAIN 12 {v}", f"RPNET RAIN 0 {v}", f"RPNET RAIN 13 {v}",
            "RPNET FRAMES 9 1 1 999 0", f"RPNET FRAMES {v}"]


# (PING carries the time of day: left out of the comparisons)
ok = []


def check(what, held):
    ok.append(held)
    print(f"\n{'ok ' if held else 'BAD'} {what}")


def names():
    return {u for _, u in log}


a = run("oldos-oldrelay", OLD, oldos)
check("(the old pair answers its frames)", a[2][0].startswith("RPNET 200") and a[3][1][:4] == b"RPRN")
b = run("oldos-newrelay", NEW, oldos)
check("old OS, new relay: every answer as the old relay's", a[1:] == b[1:])
c = run("newos-oldrelay", OLD, newos(SEA))
check("new OS, old relay: the rain as today", c[2:5] == a[2:5])
e = run("newos-newrelay", NEW, newos(SEA))
check("new OS, new relay: the weather service's rain", e[2][1][:5] == b"MRMS " and e[3][1][:4] == b"RPRN")
check("no service is told a name of the owner's", names() == {"dock-relay/1.0"})
g = run("newos-newrelay-mexico", NEW, newos(MEX))
check("nor RainViewer", names() == {"dock-relay/1.0"})
check("a view its radars don't cover: RainViewer's", g[2][1][:1].isdigit() and g[3][1][:4] == b"RPRN")
f = run("newos-newrelay-mrms-down", NEW, newos(SEA), "down")
check("the weather service down: as the old relay", f[2:5] == a[2:5])
h = run("wayback", OLD, newos(SEA), files=NEW)
check("the way back, the old relay on the new files: as today", h[2:5] == a[2:5])
t = run("newrelay-a-tile-lost", NEW, oldos[:4] + [oldos[3]], "a tile lost")
check("a tile lost: said, and fetched when asked again", t[3][0] == "RPNET 502 0" and t[4][1] == a[3][1])
sys.exit(not all(ok))
