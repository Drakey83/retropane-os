#!/usr/bin/env python3
"""The parity sheets' levels (R689): which app features really work, and how
that is known.

Each row of an app sheet's `## Build list` and `## WM parity` tables ends in
three columns: `Id` (b3, w12: the number the app itself says, apps/api/src/did.rs),
`Level` and `Proof`.

  X51v seen on the device: `today-0275.txt:2241 "the log's own words"`, or the
            user's: `owner 2026-12-21, kit de482bca: Agenda opened by pen ..."`
            emulator passed there: `emu-parity "did w12 pen, w12 key"` code
            written; `test apps/notes/src/tests.rs::name (pen, key)` or `no test`
            missing not there; the Status says what blocks it

  python tools/parity.py counts the rows by level, app by app python
  tools/parity.py tests <dir>       code rows' tests (`RP_DID=<dir>` runs) python
  tools/parity.py emulator <log>    raise rows from an emulator run's log python
  tools/parity.py x51v <log>...     raise rows from the X51v's own logs python
  tools/parity.py untried what no X51v run has shown, by app

A row is only ever raised, never lowered, and the check in
tools/remind/rules_gate.py refuses a level with no proof of its kind.
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
sys.path.insert(0, os.path.join(HERE, "remind"))
import rules_gate  # noqa: E402

RANK = {"missing": 0, "code": 1, "emulator": 2, "X51v": 3}
HEADS = {"## build list": "b", "## wm parity": "w"}
COLUMNS = ["Id", "Level", "Proof"]

# Lines the OS wrote before the apps said their own rows: what each proves.
# Several patterns must come in that order, in one log; the last is quoted. An
# "asked" alone proves a key, not the feature, so none ends on one.
LINES = [
    ("Wireless", "w1", [r"wi-fi: asked WifiPower\(false", r"wi-fi: switched off by the owner"]),
    ("Wireless", "w3", [r"the saved network heard: joining its strongest", r"wi-fi: up: joined"]),
    ("Wireless", "w4", [r"wi-fi: asked WifiScan", r"wi-fi: a scan heard"]),
    ("Wireless", "w5 b5", [r"asked WifiLeave", r"wi-fi: left", r"asked WifiJoin", r"wi-fi: up: joined"]),
    ("Wireless", "b6", [r"wi-fi: asked WifiSave", r"wi-fi: up: joined"]),
    ("Wireless", "w6", [r"asked WifiLeave", r"wi-fi: left"]),
    ("Wireless", "w7", [r"wi-fi: asked WifiForget", r"wi-fi: forgot"]),
    ("Wireless", "w19", [r"asked WifiRenew", r"renewing the address", r"wi-fi: up: joined"]),
    ("Wireless", "w20", [r"asked WifiPing", r"wi-fi: the ping: \[Ms"]),
    ("Wireless", "b4", [r"asked WifiCheck", r"wi-fi: the check: Answers"]),
    ("Wireless", "w24", [r"bluetooth: asked Power\(false", r"bluetooth: powered down"]),
    ("Wireless", "w26", [r"asked Search", r"bluetooth: found", r"asked Pair", r"bluetooth: Paired"]),
    ("Wireless", "w29", [r"asked Forget", r"bluetooth: a bond forgotten"]),
    ("Wireless", "w32", [r"asked Connect", r"Connected\(.*Audio", r"bluetooth: Streaming\("]),
    ("Contacts", "b16", [r"program map: from the card.*read in"]),
    ("Calendar", "b25", [r"program: Calendar .*loaded in"]),
    ("Contacts", "b24", [r"program: Contacts .*loaded in"]),
    ("Tasks", "b16", [r"program: Tasks .*loaded in"]),
    ("Notes", "b15", [r"program: Notes .*loaded in"]),
    ("Calculator", "b14", [r"program: Calculator .*loaded in"]),
    ("Pages", "w3", [r"program: Games: on Games", r"music: song \d+ stopped for the game|clock: .*for the game"]),
    ("Music", "w3", [r"CARDPLAY pause asked", r"CARDPLAY next asked", r"music: song \d+ (skipped|changed)"]),
    ("Music", "w4", [r"CARDPLAY repeat one asked", r"CARDPLAY repeat one -> done"]),
    ("Music", "w6 b3", [r"CARDPLAY volume \d+ asked", r"music: volume \d+ at"]),
    ("Music", "w8", [r"CARDPLAY stop asked", r"music: song \d+ stopped"]),
    ("Music", "w25", [r"CARDRADIO \d+ asked", r"station on the deck: c>p"]),
    ("Music", "b4", [r"music: volume \d+ \(as kept\)"]),
    ("Music", "b5", [r"music: the headset keeps the volume"]),
    ("Settings", "b2", [r"system: changed: desktop 1 "]),
    ("Weather", "b5", [r"radar: frame Some\(\d+\) shown"]),
]

# Two rows of one sheet that are one feature: proof of either is proof of both.
SAME = [
    ("Contacts", "b13 w12"),
    ("Tasks", "b8 w9"),
]


def sheets():
    """[(app, sheet)] of the registry, each sheet once."""
    out, seen = [], set()
    for app, sheet, _ in rules_gate.scope_registry():
        if sheet not in seen:
            seen.add(sheet)
            out.append((app, sheet))
    return out


def rows_of(text):
    """The table rows as [line index, kind, number, cells], in order."""
    kind, n, seen_rule, out = None, 0, False, []
    for i, line in enumerate(text.split("\n")):
        t = line.strip()
        if t.startswith("## "):
            kind, n, seen_rule = HEADS.get(t.lower()), 0, False
        elif kind and t.startswith("|"):
            cells = [c.strip() for c in t.strip("|").split("|")]
            if all(re.fullmatch(r":?-{3,}:?", c) for c in cells):
                seen_rule = True
                out.append([i, kind, "rule", cells])
            elif not seen_rule:
                out.append([i, kind, "head", cells])
            else:
                n += 1
                out.append([i, kind, n, cells])
        elif kind and seen_rule and not t.startswith("|"):
            kind = None
    return out


class Sheet:
    def __init__(self, app, path):
        self.app, self.path = app, path
        with open(os.path.join(REPO, path), encoding="utf-8", newline="") as fh:
            self.lines = fh.read().split("\n")
        self.rows = {}
        for i, kind, n, cells in rows_of("\n".join(self.lines)):
            if n == "head":
                cells = cells[:4] + COLUMNS
            elif n == "rule":
                cells = ["---"] * 7
            else:
                cells = (cells + [""] * 7)[:7]
                rid = cells[4] or f"{kind}{n}"
                blocked = cells[2].lower().startswith("blocked")
                cells[4] = rid
                if blocked:
                    cells[5:7] = ["missing", ""]
                elif not cells[5] or cells[5] == "missing":
                    cells[5:7] = ["code", "no test"]
                self.rows[rid] = (i, cells)
                continue
            self.put(i, cells)

    def put(self, i, cells):
        self.lines[i] = "| " + " | ".join(cells) + " |" if cells[0] != "---" else "|" + "---|" * 7

    def raise_to(self, rid, level, proof):
        """`rid` at `level` with `proof`, if that is more than it has."""
        if rid not in self.rows:
            print(f"{self.app}: no row {rid} ({proof})")
            return False
        cells = self.rows[rid][1]
        had, now = RANK[cells[5]], RANK[level]
        # "missing" is a row with no code: a mark for it is a wrong number
        if cells[5] == "missing":
            print(f"{self.app} {rid}: missing, yet {proof}")
            return False
        if now < had or (now == had and cells[6] not in ("", "no test") and not better(cells[6], proof)):
            return False
        cells[5:7] = [level, proof]
        return True

    def save(self):
        for i, cells in self.rows.values():
            self.put(i, cells)
        with open(os.path.join(REPO, self.path), "w", encoding="utf-8", newline="") as fh:
            fh.write("\n".join(self.lines))


def ways(proof):
    return set(re.findall(r"\b(shown|pen|key|soft|typed|kept)\b", proof.split('"')[-2] if '"' in proof else proof.split("(")[-1]))


def better(old, new):
    """More ways seen at the same level."""
    return len(ways(new)) > len(ways(old))


def quoted(text):
    """A log line as the sheet holds it: short, on one table row, and with no
    address of the network or devices in it (the sheets are pushed)."""
    text = re.sub(r"\b([0-9A-F]{2}:){5}[0-9A-F]{2}\b", "(device)", text.strip())
    text = re.sub(r"\b\d{1,3}(\.\d{1,3}){3}\b", "(address)", text)
    text = re.sub(r'"[^"]*"', "(name)", text)
    return text.replace("|", "/")[:90].strip()


def marks(line):
    """The rows a `program: <App>: did w12 pen, w18 key` line names (or the
    keyboard's `DONE to <App>, down ...: did w1 typed; the keys away`)."""
    m = re.search(r"program: ([^:]+): (.*)", line) or re.search(
        r"keyboard: (?:DONE|NEXT) to ([^,]+), down [^:]*: (.*)", line)
    if not m or "did " not in m[2]:
        return []
    app = "Pages" if m[2].startswith("Pages") else m[1]
    return [(app, r, w) for r, w in re.findall(r"\b([bw]\d+) (shown|pen|key|soft|typed|kept)\b", m[2].split("did ", 1)[1])]


def raise_from(files, level, source):
    books = {app: Sheet(app, path) for app, path in sheets()}
    raised = 0
    for path in files:
        with open(path, "rb") as fh:
            lines = fh.read().replace(b"\0", b"").decode("utf-8", "replace").split("\n")
        name = source or os.path.basename(path)
        said = {}
        for i, line in enumerate(lines):
            for app, rid, way in marks(line):
                at, w = said.setdefault((app, rid), (i + 1, []))
                if way not in w:
                    w.append(way)
        for (app, rid), (at, w) in said.items():
            where = name if source else f"{name}:{at}"
            if app in books:
                raised += books[app].raise_to(rid, level, f'{where} "did {rid} {", ".join(w)}"')
        for app, rids, pats in LINES:
            k = 0
            for i, line in enumerate(lines):
                if not re.search(pats[k], line):
                    continue
                k += 1
                if k == len(pats):
                    where = name if source else f"{name}:{i + 1}"
                    for rid in rids.split():
                        raised += books[app].raise_to(rid, level, f'{where} "{quoted(line)}"')
                    break
    share(books)
    for b in books.values():
        b.save()
    print(f"parity: {raised} rows raised to {level}")


def share(books):
    for app, rids in SAME:
        rows = [books[app].rows[r][1] for r in rids.split() if r in books[app].rows]
        best = max(rows, key=lambda c: (RANK[c[5]], len(ways(c[6]))))
        for c in rows:
            if c[5] != "missing" and RANK[c[5]] < RANK[best[5]]:
                c[5:7] = best[5:7]


CRATES = {"rp-app-home": "Pages"}


def from_tests(folder):
    """`RP_DID=<folder> cargo test` leaves `<package>~<module>__<test>` files,
    each a `w12 pen` line per row the test carried out."""
    books = {app: Sheet(app, path) for app, path in sheets()}
    best = {}
    for f in sorted(os.listdir(folder)):
        pkg, _, test = f.partition("~")
        app = CRATES.get(pkg, pkg.removeprefix("rp-app-").capitalize())
        if app not in books:
            continue
        where = test_file(pkg, test.split("__")[-1])
        if not where:
            continue
        with open(os.path.join(folder, f), encoding="utf-8") as fh:
            got = {}
            for line in fh:
                rid, _, way = line.strip().partition(" ")
                got.setdefault(rid, []).append(way)
        for rid, w in got.items():
            w = sorted(set(w))
            # the test that did most with it; of those, the one about least else
            score = (len([x for x in w if x != "shown"]), -len(got))
            if (app, rid) not in best or score > best[(app, rid)][0]:
                best[(app, rid)] = (score, f"test {where}::{test.split('__')[-1]} ({', '.join(w)})")
    n = 0
    for (app, rid), (_, proof) in best.items():
        n += books[app].raise_to(rid, "code", proof)
    for b in books.values():
        b.save()
    print(f"parity: {n} code rows given a test")


FILES = {}


def test_file(pkg, name):
    if pkg not in FILES:
        root = os.path.join("apps", pkg.removeprefix("rp-app-"), "src")
        FILES[pkg] = [
            (f"{root}/{f}".replace("\\", "/"), open(os.path.join(REPO, root, f), encoding="utf-8").read())
            for f in sorted(os.listdir(os.path.join(REPO, root)))
            if f.endswith(".rs")
        ]
    return next((p for p, t in FILES[pkg] if f"fn {name}(" in t), None)


def counts():
    total = dict.fromkeys(RANK, 0)
    bare = 0
    print(f"{'':12}{'X51v':>7}{'emulator':>10}{'code':>7}{'missing':>9}")
    for app, path in sheets():
        c = dict.fromkeys(RANK, 0)
        for _, cells in Sheet(app, path).rows.values():
            c[cells[5]] += 1
            bare += cells[5] == "code" and cells[6] == "no test"
        for k in c:
            total[k] += c[k]
        print(f"{app:12}{c['X51v']:7}{c['emulator']:10}{c['code']:7}{c['missing']:9}")
    print(f"{'all':12}{total['X51v']:7}{total['emulator']:10}{total['code']:7}{total['missing']:9}")
    print(f"of the code rows, {bare} have no test")


def untried():
    for app, path in sheets():
        print(f"== {app}")
        for rid, (_, c) in Sheet(app, path).rows.items():
            if c[5] in ("code", "emulator"):
                print(f"  {rid:4}{c[5]:9} {c[0][:100]}")


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "counts"
    if mode == "counts":
        counts()
    elif mode == "untried":
        untried()
    elif mode == "tests":
        from_tests(sys.argv[2])
    elif mode == "x51v":
        raise_from(sys.argv[2:], "X51v", None)
    elif mode == "emulator":
        raise_from(sys.argv[2:3], "emulator", sys.argv[3] if len(sys.argv) > 3 else "emu-parity")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
