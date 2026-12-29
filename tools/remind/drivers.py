"""Every driver's record against Dell's, and the proof behind it (rule 0).

    drivers.py            the count and each driver's state
    drivers.py check      the same, and exit 1 on a claim without proof (CI)
    drivers.py write      docs/design/device-rule0.md from the records
    drivers.py --self-test

2026-12-25. Until then the gate asked for an `Iterate:` line of 60
characters and nothing asked for a figure, so drivers slipped through on
words. Here a driver's state is never typed: it is worked out from two
figures of the same test, Dell's and ours, each copied from a run report in
the repository.

One file a driver, docs/drivers/<part>.toml (docs/drivers/README.md has the
format). What is wrong fails CI; what is only behind Dell's is owed, shown
at every session's start, and blocks nobody's unrelated work.

What this can't see is in docs/drivers/README.md, "What the guard cannot
catch". Standard library only.
"""

import os
import re
import subprocess
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RECORDS = "docs/drivers"
PAGE = "docs/design/device-rule0.md"
RUNS = "docs/reports/runs/"
# Code that is a driver: each path here needs a record that covers it.
# `drivers/*` is read from the tree, so a new driver crate can't be missed.
MUST_COVER = (
    "services/audio/",
    "services/audio-x51v/",
    "services/bt/",
    "services/bt-x51v/",
    "services/usbhost/",
    "services/video/",
    "services/wifi/",
    "services/wifi-x51v/",
    "kernel/power/",
    "hal/pxa27x/src/clocks.rs",
    "hal/pxa27x/src/rtc.rs",
)
# Drawing libraries that live in drivers/ and drive no hardware of Dell's.
NOT_DRIVERS = ("drivers/draw/", "drivers/ring/", "drivers/README.md")
# The copied values that had no verdict on 2026-12-25, when this guard was
# made. Only these may say "owed"; the list only gets shorter. A new copied
# value comes with its verdict.
OWED_COPIED = frozenset(
    """cf.mcmem1 cf.power-loader cf.power-cpld cpld.panel-id
    display.svctrl-filter display.vscoeff display.svctrl 3d.tsp 3d.ta-table sound.vmid sound.mic-boost sound.codec-power sound.i2s-on
    sound.amp-settle""".split()
)
JOB_ID = re.compile(r"^\d+\.\d+$")
READ = ("read", "part", "unread")
# "proven" is shown on the X51v; it says nothing about beating Dell's.
JOB_STATES = ("proven", "emulator", "part", "missing", "declined", "blocked")
BLOCKED = re.compile(r"^(hardware|arch \d+|owner \d{4}-\d{2}-\d{2}) .{20,}")
OWNER = re.compile(r"^owner \d{4}-\d{2}-\d{2}: .{20,}")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
TAG = "// inherited:"

BEATS, LEVEL_BEST, LEVEL, BARE, WORSE, NEVER, NOT_BUILT = (
    "beats",
    "level, nothing better found",
    "level",
    "not yet compared the same way (ours ran in a bare program)",
    "worse",
    "never compared",
    "not built",
)
# Worst first: a driver is as good as its worst figure.
ORDER = [WORSE, NEVER, BARE, LEVEL, LEVEL_BEST, BEATS]
DONE = (BEATS, LEVEL_BEST)
# Dell's figures are taken in the whole of Windows Mobile, so ours count only
# out of the whole OS (decided 2026-12-26: a bare program carries none of the
# OS's own load, so its figures flatter us). The line only the
# OS writes as it comes up (`rp_today::MARKER`).
OS_UP = "RETROPANE-TODAY-UP"


def flat(text):
    return re.sub(r"\s+", " ", text).strip()


def numbers(text):
    """The numbers in `text` ("2,760" read as 2760)."""
    return [float(n) for n in re.findall(r"\d+(?:\.\d+)?", re.sub(r"(?<=\d),(?=\d{3}\b)", "", text))]


def said(quote, value, unit):
    """Whether `quote` holds the figure: as it is, or for a figure in ms as
    the same time in us, exactly (9.023 ms is "9023 us"; 9 ms is not)."""
    if float(value) in numbers(quote):
        return True
    times = re.findall(r"(?<![\d.,])(\d+) us\b", quote) if unit == "ms" else []
    return any(abs(float(value) * 1000 - int(t)) < 1e-6 for t in times)


class Book:
    """The records of one tree (`root`), read once."""

    def __init__(self, root=ROOT, logs=None):
        self.root = root
        self.logs = logs  # the folder holding local/ (None: not on this PC)
        self.records, self.bad = {}, []
        folder = os.path.join(root, RECORDS)
        for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
            if not name.endswith(".toml"):
                continue
            try:
                with open(os.path.join(folder, name), "rb") as fh:
                    self.records[name[:-5]] = tomllib.load(fh)
            except tomllib.TOMLDecodeError as e:
                self.bad.append(f"{RECORDS}/{name}: {e}")

    def read(self, path):
        try:
            with open(os.path.join(self.root, path), encoding="utf-8") as fh:
                return fh.read()
        except (OSError, UnicodeDecodeError):
            return None

    # -- one figure's proof ------------------------------------------------

    def evidence(self, e, where, value=None, unit=None):
        """The reasons `e` (run, quote, log) proves nothing; empty when it does."""
        run, quote = str(e.get("run", "")), flat(str(e.get("quote", "")))
        if not run.startswith(RUNS) or not run.endswith(".md") or run.endswith("README.md"):
            return [f"{where}: names no run report (`run` = {RUNS}<report>.md)"]
        text = self.read(run)
        if text is None:
            return [f"{where}: its run report {run} does not exist"]
        bad = []
        if not re.search(r"\bX51v\b", text):
            bad.append(f"{where}: {run} does not say it ran on the X51v (an emulator's or an X50v's figure proves nothing here)")
        if len(quote) < 8 or quote not in flat(text):
            bad.append(f"{where}: its quote is not a line of {run}")
        elif value is not None and not said(quote, value, unit):
            bad.append(f"{where}: the figure {value} is not in its quote \"{quote[:80]}\"")
        log = str(e.get("log", ""))
        if not log.startswith("local/"):
            bad.append(f"{where}: names no log (`log` = local/<the run's whole log>)")
        elif self.logs:
            try:
                with open(os.path.join(self.logs, log), encoding="utf-8", errors="replace") as fh:
                    if quote not in flat(fh.read()):
                        bad.append(f"{where}: its quote is not in the device's own log {log}")
            except OSError:
                bad.append(f"{where}: its log {log} is not on this PC")
        return bad

    def whole_os(self, run, where, side):
        """The reasons `run` isn't shown to have been in the whole OS."""
        if side != "ours" or run["whole_os"] is not True:
            return [f"{where}: `whole_os` is true on a figure of ours, or left out"]
        if self.logs:
            try:
                with open(os.path.join(self.logs, str(run.get("log"))), encoding="utf-8", errors="replace") as fh:
                    if OS_UP not in fh.read():
                        return [f"{where}: its log never says {OS_UP}: that was no run of the whole OS"]
            except OSError:
                pass  # (`evidence` has said so)
        return []

    # -- states, worked out ------------------------------------------------

    def measure_state(self, m):
        dell, ours = m.get("dell") or [], m.get("ours") or []
        if not dell or not ours or m.get("not_same_test"):
            return NEVER
        d, o = float(dell[-1]["value"]), float(ours[-1]["value"])
        margin = abs(d) * float(m.get("noise", 5)) / 100
        gain = (d - o) if m.get("better") == "lower" else (o - d)
        if gain < -margin:
            return WORSE
        if ours[-1].get("whole_os") is not True:
            return BARE
        if gain > margin:
            return BEATS
        return LEVEL_BEST if m.get("best_proof") else LEVEL

    def state(self, part):
        r = self.records[part]
        if not r.get("code"):
            return NOT_BUILT
        states = [self.measure_state(m) for m in r.get("measure", [])]
        return min(states, key=ORDER.index) if states else NEVER

    def jobs_owed(self, part):
        return sum(1 for j in self.records[part].get("job", []) if j.get("state") == "missing")

    def jobs(self):
        """Every job with its record, in the order of their numbers."""
        number = lambda j: [int(n) for n in str(j.get("id", "")).split(".") if n.isdigit()]
        return sorted(((r, j) for r in self.records.values() for j in r.get("job", [])), key=lambda rj: number(rj[1]))

    def job_totals(self):
        jobs = [j for _, j in self.jobs()]
        count = lambda key, names: ", ".join(f"{sum(j.get(key) == n for j in jobs)} {n}" for n in names)
        return f"{len(jobs)} jobs. Dell's code: {count('read', READ)}. Ours: {count('state', JOB_STATES)}."

    def owed_copied(self):
        return [c.get("id") for r in self.records.values() for c in r.get("copied", []) if c.get("verdict") == "owed"]

    # -- what is wrong -----------------------------------------------------

    def problems(self, tags=None):
        bad = list(self.bad)
        ids = set()
        known = {j.get("id") for _, j in self.jobs()}
        for part, r in self.records.items():
            here = f"{RECORDS}/{part}.toml"
            if not r.get("title"):
                bad.append(f"{here}: no title")
            for p in r.get("code", []):
                if not os.path.exists(os.path.join(self.root, p)):
                    bad.append(f"{here}: its code {p} does not exist")
            if r.get("code") and not r.get("measure"):
                bad.append(f"{here}: a built driver with no `[[measure]]`: name what is to be compared")
            for m in r.get("measure", []):
                bad += self.measure_problems(f"{here}: {m.get('id')}", m)
                bad += [f"{here}: two measures named {m.get('id')}"] if (part, m.get("id")) in ids else []
                ids.add((part, m.get("id")))
            for j in r.get("job", []):
                bad += self.job_problems(here, j, known)
                bad += [f"{here}: two jobs numbered {j.get('id')}"] if ("job", j.get("id")) in ids else []
                ids.add(("job", j.get("id")))
            for c in r.get("copied", []):
                bad += self.copied_problems(here, c)
        bad += self.uncovered()
        if tags is not None:
            bad += self.tag_problems(tags)
        return bad

    def measure_problems(self, where, m):
        bad = []
        if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", str(m.get("id", ""))):
            bad.append(f"{where}: its id is not lower-case words with -")
        if m.get("better") not in ("lower", "higher"):
            bad.append(f"{where}: `better` is lower or higher")
        if not 0 <= float(m.get("noise", 5)) <= 25:
            bad.append(f"{where}: noise is a percent, 0 to 25")
        for key in ("what", "unit", "test"):
            if len(str(m.get(key, ""))) < (1 if key == "unit" else 10):
                bad.append(f"{where}: `{key}` is missing")
        if "state" in m or "verdict" in m:
            bad.append(f"{where}: a state is worked out from the figures, never written")
        for side in ("dell", "ours"):
            last = ""
            for run in m.get(side, []):
                at = f"{where} ({side}, {run.get('date')})"
                if not isinstance(run.get("value"), (int, float)):
                    bad.append(f"{at}: no `value`")
                    continue
                if not DATE.match(str(run.get("date", ""))) or str(run["date"]) < last:
                    bad.append(f"{at}: runs are in date order, YYYY-MM-DD")
                last = str(run.get("date", ""))
                bad += self.evidence(run, at, run["value"], m.get("unit"))
                if "whole_os" in run:
                    bad += self.whole_os(run, at, side)
        ours = [r for r in m.get("ours", []) if isinstance(r.get("value"), (int, float))]
        # The first run of Dell's own test: ours before it were another test's
        # (`weakened` takes it only where `not_same_test` had said so already).
        firsts = [i for i, r in enumerate(ours) if r.get("first_same_test")]
        if firsts:
            ours = ours[firsts[-1]:]
        # A bare program's figure is no mark for the whole OS's to keep.
        ours = [r for r in ours if r.get("whole_os") == ours[-1].get("whole_os")]
        if len(ours) > 1:
            pick = min if m.get("better") == "lower" else max
            best, now = pick(r["value"] for r in ours[:-1]), ours[-1]["value"]
            lost = (now - best) if m.get("better") == "lower" else (best - now)
            if lost > abs(best) * float(m.get("noise", 5)) / 100 and not OWNER.match(str(ours[-1].get("accepted", ""))):
                bad.append(
                    f"{where}: got worse, {best} to {now} {m.get('unit')}: fix it, or the owner's own words "
                    "(`accepted` = \"owner YYYY-MM-DD: ...\")"
                )
        if m.get("best_proof"):
            bad += self.evidence(m["best_proof"], f"{where} (nothing better)")
        return bad

    def job_problems(self, here, j, known):
        """A job of Dell's driver: its state is typed (nothing here can work
        it out), so a reason goes with every one that isn't done."""
        what, st, note = j.get("what"), j.get("state"), str(j.get("note", ""))
        at = f"{here}: job {j.get('id')}"
        if not what or not j.get("source") or not JOB_ID.match(str(j.get("id", ""))):
            return [f"{at}: a job needs `id` (\"14.2\"), `what` and `source`"]
        bad = []
        if j.get("read") not in READ:
            bad.append(f"{at}: `read` (how far Dell's code is read) is one of {', '.join(READ)}")
        if st not in JOB_STATES:
            return bad + [f"{at}: `state` is one of {', '.join(JOB_STATES)}"]
        paths = j.get("code") or []
        bad += [f"{at}: its code {p} does not exist" for p in paths if not os.path.exists(os.path.join(self.root, p))]
        if st in ("proven", "emulator") and not paths and len(note) < 10:
            bad.append(f"{at}: {st}, and names neither `code` nor a `note` of what does it")
        if st in ("part", "declined") and len(note) < 10:
            bad.append(f"{at}: {st} needs a `note`: what is left, or why not")
        if st == "blocked" and not BLOCKED.match(note):
            bad.append(f"{at}: blocked needs a `note`: \"hardware|arch N|owner YYYY-MM-DD <why, 20+ characters>\"")
        if st == "missing" and not re.fullmatch(r"R\d+", str(j.get("reminder", ""))):
            if j.get("with") not in known or j.get("with") == j["id"]:
                bad.append(f"{at}: missing needs its `reminder` (\"R740\") or the job it comes `with` (\"1.5\")")
        return bad

    def copied_problems(self, here, c):
        cid, verdict = str(c.get("id", "")), c.get("verdict")
        where = f"{here}: copied value {cid}"
        if verdict == "owed":
            return [] if cid in OWED_COPIED else [
                f"{where}: a new copied value can't be owed: beat it, or measure that nothing beats it, first"
            ]
        if verdict in ("best", "beaten"):
            return self.evidence(c, where)
        if verdict == "hardware":
            text = self.read(str(c.get("source", ""))) if str(c.get("source", "")).startswith("docs/hw/") else None
            q = flat(str(c.get("quote", "")))
            return [] if text and len(q) >= 20 and q in flat(text) else [
                f"{where}: a hardware fact quotes the docs/hw page that shows it (`source`, `quote`)"
            ]
        return [f"{where}: verdict is owed, best, beaten or hardware"]

    def uncovered(self):
        """Driver code no record covers."""
        paths = [p for p in MUST_COVER if os.path.exists(os.path.join(self.root, p))]
        folder = os.path.join(self.root, "drivers")
        if os.path.isdir(folder):
            paths += [f"drivers/{n}/" for n in sorted(os.listdir(folder)) if os.path.isdir(os.path.join(folder, n))]
        return [
            f"{p} is a driver with no record in {RECORDS}/ (its Dell figures and ours come with it)"
            for p in paths
            if not p.startswith(NOT_DRIVERS) and not self.parts_of(p)
        ]

    def tag_problems(self, tags):
        """Each `// inherited:` line in the code has its row, and each row
        still in the code its line: matched by file and the line's own text."""
        rows = {}
        bad = []
        for part, r in self.records.items():
            for c in r.get("copied", []):
                rows[(c.get("path"), flat(str(c.get("tag", ""))))] = (part, c)
        for path, text in tags:
            if (path, flat(text)) not in rows:
                bad.append(f"{path}: copied value `{text[:70]}` has no `[[copied]]` row with a verdict in {RECORDS}/")
        have = {(p, flat(t)) for p, t in tags}
        for key, (part, c) in rows.items():
            if c.get("verdict") == "beaten":
                if key in have:
                    bad.append(f"{RECORDS}/{part}.toml: {c.get('id')} is beaten but its tag is still in {key[0]}")
            elif key not in have:
                bad.append(f"{RECORDS}/{part}.toml: {c.get('id')}: no such tag in {key[0]} (a value replaced is `beaten`, with its run)")
        return bad

    def parts_of(self, path):
        """The records whose code holds `path` (the longest prefix wins)."""
        hits = [(len(p), part) for part, r in self.records.items() for p in r.get("code", []) if path.startswith(p)]
        top = max((n for n, _ in hits), default=0)
        return sorted({part for n, part in hits if n == top})

    # -- a commit ----------------------------------------------------------

    def commit_problem(self, paths, message):
        """None, or why a commit touching `paths` breaks the record rule."""
        touched = set()
        for p in sorted(paths):
            if not re.search(r"\.(rs|c|h|s|S|ld|bin)$", p) or p.startswith(RECORDS):
                continue
            parts = self.parts_of(p)
            touched.update(parts)
            if not parts and p.startswith("drivers/") and not p.startswith(NOT_DRIVERS):
                return f"{p} is driver code with no record in {RECORDS}/ (docs/drivers/README.md)"
        named = {}
        for line in re.findall(r"^\s*Record:\s*(.+)$", message, re.M):
            head, _, why = line.partition(":") if re.match(r"^[a-z0-9-]+ none:", line) else (line, "", "")
            if why:
                part = head.split()[0]
                if len(why.strip().strip("\"'")) >= 20:
                    named.setdefault(part, set())
                continue
            for word in re.findall(r"[a-z0-9-]+\.[a-z0-9-]+", line):
                part, _, mid = word.partition(".")
                if mid not in {m.get("id") for m in self.records.get(part, {}).get("measure", [])}:
                    return f"`Record: {word}` names no measure in {RECORDS}/{part}.toml"
                named.setdefault(part, set()).add(mid)
        missing = sorted(touched - set(named))
        if missing:
            part = missing[0]
            ids = ", ".join(f"{part}.{m.get('id')}" for m in self.records[part].get("measure", []))
            return (
                f"this changes the {part} driver (now: {self.state(part)}) and names no record: add `Record: "
                f"<{ids}>` for the figures it may move, or `Record: {part} none: <why no figure can move, 20+ characters>`"
            )
        return None

    def weakened(self, old):
        """What this tree's records dropped or loosened against `old`'s (a Book)."""
        bad = []
        for part, was in old.records.items():
            now = self.records.get(part)
            if now is None:
                bad.append(f"the record of {part} is gone")
                continue
            have = {m.get("id"): m for m in now.get("measure", [])}
            for m in was.get("measure", []):
                n = have.get(m.get("id"))
                if n is None:
                    bad.append(f"{part}.{m.get('id')} is gone from its record")
                    continue
                if float(n.get("noise", 5)) > float(m.get("noise", 5)):
                    bad.append(f"{part}.{m.get('id')}: its noise was widened")
                if n.get("better") != m.get("better"):
                    bad.append(f"{part}.{m.get('id')}: `better` was turned round")
                if m.get("not_same_test") and not n.get("not_same_test") and n.get("ours") == m.get("ours") and n.get("dell") == m.get("dell"):
                    bad.append(f"{part}.{m.get('id')}: called the same test with no new run")
                if not m.get("not_same_test") and any(
                    r.get("first_same_test") and r not in m.get("ours", []) for r in n.get("ours", [])
                ):
                    bad.append(f"{part}.{m.get('id')}: `first_same_test` on a figure that was already compared")
                for side in ("dell", "ours"):
                    for run in m.get(side, []):
                        if run not in n.get(side, []):
                            bad.append(f"{part}.{m.get('id')}: {side}'s run of {run.get('date')} was removed or changed")
            cids = {c.get("id") for c in now.get("copied", [])}
            bad += [f"{part}: copied value {c.get('id')} left the record" for c in was.get("copied", []) if c.get("id") not in cids]
            if was.get("code") and not now.get("code"):
                bad.append(f"{part}: its code was emptied, so it would read as not built")
        return bad

    # -- what is shown -----------------------------------------------------

    def summary(self):
        """At most a few lines: what a session's start prints first."""
        if not self.records:
            return ""
        states = {p: self.state(p) for p in self.records}
        built = [p for p in states if states[p] != NOT_BUILT]
        done = [p for p in built if states[p] in DONE]
        by = lambda s: ", ".join(p for p in built if states[p] == s) or "none"
        jobs = sum(self.jobs_owed(p) for p in self.records)
        return "\n".join(
            [
                f"RULE 0, DRIVERS OWED: {len(built) - len(done)} of {len(built)} built drivers are NOT proven to beat Dell's on the X51v "
                f"(docs/drivers/, `python tools/remind/drivers.py`).",
                f"  worse: {by(WORSE)}",
                f"  ours ran only in a bare program, not the whole OS: {by(BARE)}",
                f"  never compared in the same test: {by(NEVER)}",
                f"  only level: {by(LEVEL)}",
                f"  copied values with no verdict: {len(self.owed_copied())}; Dell's jobs missing: {jobs}; "
                f"not built: {', '.join(p for p in states if states[p] == NOT_BUILT) or 'none recorded'}",
            ]
        )

    def page(self):
        out = [
            "# Every driver against Dell's (rule 0)",
            "",
            f"Made by `python tools/remind/drivers.py write` from `{RECORDS}/*.toml`: edit those, never this page. "
            "Each state is worked out from the last figure on each side, both measured on the X51v. "
            f"The format, and what the guard cannot catch: [{RECORDS}/README.md](../drivers/README.md).",
            "",
            "| Driver | State | Figure | Dell's | Ours | |",
            "|---|---|---|---|---|---|",
        ]
        show = lambda runs, unit: f"{runs[-1]['value']:,} {unit}" if runs else "not measured"
        for part, r in self.records.items():
            first = True
            for m in r.get("measure", []) or [{}]:
                name = f"**{r.get('title')}**" if first else ""
                state = self.state(part) if first else ""
                first = False
                if not m:
                    out.append(f"| {name} | {state} | | | | |")
                    continue
                out.append(
                    f"| {name} | {state} | {m.get('what')} | {show(m.get('dell'), m.get('unit'))} | "
                    f"{show(m.get('ours'), m.get('unit'))} | {self.measure_state(m)}"
                    + (f": {m['not_same_test']}" if m.get("not_same_test") else "")
                    + (f" ({m['note']})" if m.get("note") else "")
                    + " |"
                )
        out += [
            "",
            "## Dell's jobs",
            "",
            self.job_totals(),
            "",
            "*Proven* means shown working on the X51v, as written by whoever did the job: it does not say ours beats Dell's.",
            "",
            "| ID | Driver | Job | Dell's code | Ours | Source | What is left, or why |",
            "|---|---|---|---|---|---|---|",
        ]
        for r, j in self.jobs():
            left = "; ".join(str(x) for x in (j.get("note"), j.get("reminder"), j.get("with") and f"with {j['with']}") if x)
            out.append(
                f"| {j.get('id')} | {r.get('title')} | {j.get('what')} | {j.get('read')} | {j.get('state')} | {j.get('source')} | {left} |"
            )
        out += ["", "## Copied values", "", "| Value | Where | Verdict |", "|---|---|---|"]
        for part, r in self.records.items():
            for c in r.get("copied", []):
                out.append(f"| {c.get('id')}: {c.get('what')} | `{c.get('path')}` | {c.get('verdict')} |")
        return "\n".join(out) + "\n"


def code_tags(root):
    """Every `// inherited:` line in the shipped Rust: (path, its text)."""
    out = subprocess.run(
        ["git", "grep", "--untracked", "-n", "-F", TAG, "--", "*.rs", ":!xtask"],
        cwd=root,
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=30,
    )
    if out.returncode not in (0, 1):
        raise RuntimeError(out.stderr.strip())
    tags = []
    for line in out.stdout.splitlines():
        path, _, text = line.split(":", 2)
        tags.append((path, text[text.index(TAG) + len(TAG):].strip()))
    return tags


def logs_of(root):
    """The main checkout's folder when it keeps device logs (`local/`): a
    worktree has none of its own. None elsewhere (GitHub)."""
    out = subprocess.run(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=root, capture_output=True, text=True, timeout=10
    )
    main = os.path.dirname(out.stdout.strip()) if out.returncode == 0 else ""
    return main if main and os.path.isdir(os.path.join(main, "local", "cardlog")) else None


def book_at(rev, root):
    """The records as `rev` holds them ("" is what is staged)."""
    book = Book.__new__(Book)
    book.root, book.logs, book.records, book.bad = root, None, {}, []
    list_ = ["ls-tree", "--name-only", rev] if rev else ["ls-files", "--cached", "--"]
    ls = subprocess.run(["git", *list_, RECORDS + "/"], cwd=root, capture_output=True, text=True, timeout=10)
    if ls.returncode != 0:
        raise RuntimeError(ls.stderr.strip())
    for path in ls.stdout.split():
        if path.endswith(".toml"):
            text = subprocess.run(["git", "show", f"{rev}:{path}"], cwd=root, capture_output=True, timeout=10).stdout
            book.records[os.path.basename(path)[:-5]] = tomllib.loads(text.decode("utf-8"))
    return book


def gate(paths, message, root, staged=False):
    """rules_gate.py's question: None, or why this commit is refused.
    `staged`: judge the records git is about to commit, not the folder's
    (git's own hook; before the command runs nothing is staged yet)."""
    book = book_at("", root) if staged else Book(root)
    if book.bad:
        return book.bad[0]
    if not book.records and not book_at("HEAD", root).records:
        return None  # a branch from before the records
    lost = book.weakened(book_at("HEAD", root))
    if lost and not re.search(r"^\s*Records-owner: owner \d{4}-\d{2}-\d{2}: .{20,}", message, re.M):
        return (
            "a driver's record only gains proof: " + "; ".join(lost[:3])
            + " (only the owner's decision changes that: `Records-owner: owner YYYY-MM-DD: <the decision>`)"
        )
    if paths is None:
        return None
    return book.commit_problem(paths, message)


def changed_since(book, root):
    """Figures of ours older than their driver's code: still shown as they
    stand, with this said beside them (a run is due, nothing fails)."""
    out = []
    for part, r in book.records.items():
        runs = [(m["ours"][-1]["date"], m["id"]) for m in r.get("measure", []) if m.get("ours")]
        if not runs:
            continue
        log = subprocess.run(
            ["git", "log", "-1", "--format=%as", "--", *r.get("code", [])], cwd=root, capture_output=True, text=True, timeout=60
        ).stdout.strip()
        out += [f"{part}.{mid} (measured {date}, the code changed {log})" for date, mid in runs if log > date]
    return out


def main():
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    if "--self-test" in sys.argv:
        import drivers_test

        return drivers_test.run_all()
    mode = sys.argv[1] if len(sys.argv) > 1 else "show"
    book = Book(ROOT, logs_of(ROOT))
    if mode == "write":
        with open(os.path.join(ROOT, PAGE), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(book.page())
        return 0
    print(book.summary())
    if mode == "show":
        for part in book.records:
            print(f"    {part:12} {book.state(part)}")
            for m in book.records[part].get("measure", []):
                print(f"        {part}.{m.get('id')}: {book.measure_state(m)}")
        for old in changed_since(book, ROOT):
            print(f"    measured on older code: {old}")
        return 0
    bad = book.problems(code_tags(ROOT))
    if (book.read(PAGE) or "") != book.page():
        bad.append(f"{PAGE} is stale: run `python tools/remind/drivers.py write`")
    for b in bad:
        print("  " + b)
    print(f"drivers: {len(book.records)} records, {len(bad)} problems")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    sys.exit(main())
