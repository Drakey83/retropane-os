"""drivers.py's own tests: a made-up tree, and every way tried to pass the
guard with words alone. Run by `drivers.py --self-test` (`cargo xtask
drivers`, in CI)."""

import copy
import json
import os
import tempfile

import drivers

RUN = drivers.RUNS + "2026-12-01-a.md"
EMU = drivers.RUNS + "2026-12-01-emu.md"
LOG = "local/a.txt"
LINES = ["BENCH delay 20 ms", "BENCH ours 10 ms", "BENCH ours 19.5 ms", "BENCH ours 30 ms", "BENCH rate 2,760 kbit/s"]
US = "BENCH ours 9023 us"
OS_LOG = "local/os.txt"


def run(value, quote, date="2026-12-01", **more):
    return {"value": value, "date": date, "run": RUN, "log": LOG, "quote": quote, **more}


def whole(value, quote, date="2026-12-01", **more):
    """A figure of ours out of the whole OS."""
    return run(value, quote, date, log=OS_LOG, whole_os=True, **more)


def measure(**more):
    m = {
        "id": "delay",
        "what": "the delay to a tap",
        "unit": "ms",
        "better": "lower",
        "noise": 5,
        "test": "the same twenty taps",
        "dell": [run(20, LINES[0])],
        "ours": [whole(10, LINES[1])],
    }
    m.update(more)
    return {k: v for k, v in m.items() if v is not None}


def tree(d):
    files = {
        RUN: "# a run\n- **Unit:** the owner's X51v\n```\n" + "\n".join([*LINES, US]) + "\n```\n",
        EMU: "# a run\n- the emulator\n```\n" + "\n".join(LINES) + "\n```\n",
        LOG: "\n".join([*LINES[:4], US]) + "\n",
        OS_LOG: "\n".join([drivers.OS_UP, *LINES[:4], US]) + "\n",
        "drivers/pen/src/lib.rs": "//",
        "docs/hw/pen.md": "The pen's line falls when the pen touches the glass, always.",
    }
    for path, text in files.items():
        os.makedirs(os.path.dirname(os.path.join(d, path)), exist_ok=True)
        with open(os.path.join(d, path), "w", encoding="utf-8") as fh:
            fh.write(text)


def book(d, *measures, logs=True, **record):
    b = drivers.Book(d, d if logs else None)
    b.records = {"pen": {"title": "Pen", "code": ["drivers/pen/"], "measure": list(measures), **record}}
    return b


def run_tests(d, say):
    B, L, W, N = drivers.BEATS, drivers.LEVEL, drivers.WORSE, drivers.NEVER
    # The state comes from the figures.
    for name, m, want in [
        ("half Dell's delay", measure(), B),
        ("inside the noise", measure(ours=[whole(19.5, LINES[2])]), L),
        ("behind", measure(ours=[run(30, LINES[3])]), W),
        ("higher is better", measure(better="higher"), W),
        ("no figure of ours", measure(ours=None), N),
        ("no figure of Dell's", measure(dell=None), N),
        ("two different tests", measure(not_same_test="ours is raw"), N),
        ("level, and nothing better found", measure(ours=[whole(19.5, LINES[2])], best_proof=run(0, LINES[2])), drivers.LEVEL_BEST),
        ("ahead in a bare program", measure(ours=[run(10, LINES[1])]), drivers.BARE),
        ("level in a bare program", measure(ours=[run(19.5, LINES[2])], best_proof=run(0, LINES[2])), drivers.BARE),
        ("behind even in a bare program", measure(ours=[run(30, LINES[3])]), W),
        ("the whole OS, then a bare program", measure(ours=[whole(10, LINES[1]), run(10, LINES[1])]), drivers.BARE),
    ]:
        b = book(d, m)
        say(b.measure_state(m) == want and b.state("pen") == want, f"state: {name}: {b.measure_state(m)}")
    both = book(d, measure(), measure(id="jitter", ours=None))
    say(both.state("pen") == N, "a driver is as good as its worst figure")
    say("1 of 1 built drivers are NOT" in both.summary() and "never compared in the same test: pen" in both.summary(), "the count at session start")
    say("0 of 1 built drivers are NOT" in book(d, measure()).summary(), "a proven driver leaves the count")

    # Words alone. Each must be refused.
    good = run(10, LINES[1])
    without = lambda k: {a: v for a, v in good.items() if a != k}
    say(book(d, measure()).problems() == [], f"an honest record passes: {book(d, measure()).problems()}")
    say(book(d, measure(ours=[run(9.023, US)])).problems() == [], "a time in us, given in ms, exactly")
    for name, m in [
        ("a time in us rounded to ms", measure(ours=[run(9, US)])),
        ("a time in us given as kbit/s", measure(unit="kbit/s", ours=[run(9.023, US)])),
        ("a win with no run", measure(ours=[without("run")])),
        ("a win naming a report that isn't there", measure(ours=[{**good, "run": drivers.RUNS + "none.md"}])),
        ("a win naming a design page", measure(ours=[{**good, "run": "docs/hw/pen.md"}])),
        ("a win from the emulator", measure(ours=[{**good, "run": EMU}])),
        ("a win with no line quoted", measure(ours=[{**good, "quote": ""}])),
        ("a line that isn't in the report", measure(ours=[{**good, "quote": "BENCH ours 1 ms"}])),
        ("a better figure than the line's", measure(ours=[{**good, "value": 1}])),
        ("a win with no log", measure(ours=[without("log")])),
        ("a log that isn't on the PC", measure(ours=[{**good, "log": "local/none.txt"}])),
        ("a report's line that isn't in the device's log", measure(dell=[run(2760, LINES[4])])),
        ("a state written by hand", measure(state="beats")),
        ("noise wide enough to hide a loss", measure(noise=90)),
        ("no test named", measure(test="same")),
        ("a figure that got worse, called fine", measure(ours=[good, run(19.5, LINES[2], "2026-12-02", accepted="it is fine really, no need")])),
        ("nothing better, with no run", measure(ours=[run(19.5, LINES[2])], best_proof={"quote": "trust me on this"})),
    ]:
        say(book(d, m).problems() != [], f"refused: {name}")
    say(book(d).problems() != [], "refused: a built driver with nothing to compare")
    say(book(d, measure(), code=["drivers/other/"]).problems() != [], "refused: a driver crate no record covers")
    say(
        book(d, measure(ours=[good, run(19.5, LINES[2], "2026-12-02", accepted="owner 2026-12-02: yes, keep it for the longer battery")])).problems() == [],
        "a worse figure the owner took",
    )
    say(book(d, measure(ours=[run(30, LINES[3])])).problems() == [], "behind Dell's is owed, and blocks nobody")
    say(book(d, measure(), logs=False).problems() == [], "GitHub has no device logs: the report is still held to its quote")

    # Only the whole OS's figure is a win, and its log says it was the OS.
    later = whole(19.5, LINES[2], "2026-12-02")
    say(book(d, measure(ours=[good, later])).problems() == [], "slower in the whole OS than in the bare program is no step back")
    say(book(d, measure(ours=[whole(10, LINES[1]), later])).problems() != [], "refused: slower than the whole OS was before")
    say(book(d, measure(ours=[{**good, "whole_os": True}])).problems() != [], "refused: a bare program's log called the whole OS")
    say(book(d, measure(ours=[{**good, "whole_os": "yes"}])).problems() != [], "refused: words for the whole OS")
    say(book(d, measure(dell=[whole(20, LINES[0])])).problems() != [], "refused: the whole OS on Dell's side")

    # Copied values.
    tag = ("drivers/pen/src/lib.rs", "iv-A6 Audio, Dell")
    row = lambda **k: {"id": "sound.vmid", "what": "a wait", "path": tag[0], "tag": tag[1], "verdict": "owed", **k}
    copied = lambda c, tags: book(d, measure(), copied=[c]).problems(tags)
    say(copied(row(), [tag]) == [], "a value owed since 2026-12-25")
    say(copied(row(id="pen.new"), [tag]) != [], "refused: a new copied value called owed")
    say(copied(row(), [tag, ("a.rs", "Dell")]) != [], "refused: a copied value with no row")
    say(copied(row(verdict="best"), [tag]) != [], "refused: called best with no run")
    say(copied(row(verdict="best", **good), [tag]) == [], "best, by a run")
    say(copied(row(verdict="beaten", **good), [tag]) != [], "refused: beaten, its tag still in the code")
    say(copied(row(verdict="beaten", **good), []) == [], "beaten and gone")
    say(copied(row(verdict="hardware", source="docs/hw/pen.md", quote="obviously a hardware fact"), [tag]) != [], "refused: a hardware fact the page doesn't say")
    say(copied(row(verdict="hardware", source="docs/hw/pen.md", quote="line falls when the pen touches"), [tag]) == [], "a hardware fact, quoted")
    say(copied(row(verdict="fine"), [tag]) != [], "refused: a verdict of its own")

    # Dell's jobs.
    job = lambda **k: book(d, measure(), job=[{"id": "3.2", "what": "the light", "source": "docs/hw/pen.md", "read": "read", **k}]).problems()
    say(job(state="proven") != [] and job(state="proven", code=["drivers/none.rs"]) != [], "refused: a job done nowhere")
    say(job(state="proven", code=["drivers/pen/"]) == [] and job(state="emulator", note="the shell's own face") == [], "a job done")
    say(job(state="built", code=["drivers/pen/"]) != [], "refused: a job \"built\", emulator only or not")
    say(job(state="proven", code=["drivers/pen/"], read="yes") != [] and job(state="proven", code=["drivers/pen/"], id="3") != [], "refused: a job with no reading or number")
    say(job(state="missing") != [] and job(state="missing", reminder="R740") == [], "a missing job names its reminder")
    say(job(state="missing", **{"with": "9.9"}) != [] and job(state="missing", **{"with": "3.2"}) != [], "refused: missing with a job that isn't there, or itself")
    say(job(state="part") != [] and job(state="declined") != [], "refused: part or declined with no reason")
    say(job(state="blocked", note="soon") != [] and job(state="blocked", note="hardware the board has no such wire at all") == [], "blocked says by what")
    two = [{"id": i, "what": "a job", "source": "docs/hw/pen.md", "read": "part", "state": "missing", **k} for i, k in (("3.10", {"with": "3.2"}), ("3.2", {"reminder": "R1"}))]
    b = book(d, measure(), job=two)
    say(b.problems() == [] and [j["id"] for _, j in b.jobs()] == ["3.2", "3.10"] and "2 jobs. Dell's code: 0 read, 2 part" in b.page(), "jobs in their numbers' order, counted")
    say(book(d, measure(), job=[two[1], two[1]]).problems() != [], "refused: two jobs with one number")

    # A commit.
    b = book(d, measure())
    pen = {"drivers/pen/src/lib.rs"}
    for name, paths, message, ok in [
        ("a driver change naming no record", pen, "faster pen\n\nIterate: long words", False),
        ("naming the figure it may move", pen, "faster pen\n\nRecord: pen.delay", True),
        ("naming a measure that isn't there", pen, "x\n\nRecord: pen.speed", False),
        ("none, with no reason", pen, "x\n\nRecord: pen none: no", False),
        ("none, with the reason", pen, "x\n\nRecord: pen none: comments only, no code differs", True),
        ("the record named in passing", pen, "x (see Record of pen.delay)", False),
        ("another area", {"shell/core/src/a.rs", "docs/a.md"}, "x", True),
        ("a new driver with no record", {"drivers/new/src/lib.rs"}, "x\n\nRecord: pen.delay", False),
        ("a drawing library", {"drivers/draw/src/lib.rs"}, "x", True),
    ]:
        say((b.commit_problem(paths, message) is None) == ok, f"commit: {name}: {b.commit_problem(paths, message)}")

    # A record only gains proof.
    old = book(d, measure(ours=[good]), copied=[row()])
    change = lambda **k: book(d, measure(**{"ours": [good], **k}), copied=[row()]).weakened(old)
    say(change() == [] and change(ours=[good, run(19.5, LINES[2], "2026-12-02")]) == [], "a run added")
    say(change(ours=None) != [], "refused: a run removed")
    say(change(ours=[{**good, "value": 1}]) != [], "refused: a run rewritten")
    say(change(noise=20) != [], "refused: the noise widened")
    say(change(better="higher") != [], "refused: better turned round")
    say(change(id="other") != [], "refused: a measure dropped for an easier one")
    say(book(d, measure()).weakened(old) != [], "refused: a copied value dropped from the record")
    say(book(d, measure(), copied=[row()], code=[]).weakened(old) != [], "refused: a built driver called not built")
    raw = book(d, measure(ours=[good], not_same_test="ours is raw"))
    say(book(d, measure(ours=[good])).weakened(raw) != [], "refused: called the same test with no new run")
    # Dell's own test run at last: the raw run before it stops counting, a
    # later one that got worse doesn't, and nobody else may use the word.
    ours = [good, run(19.5, LINES[2], "2026-12-02", first_same_test="twenty taps; the run before was raw")]
    say(book(d, measure(ours=ours)).problems() == [], "the first run of Dell's test against a raw one")
    say(book(d, measure(ours=ours)).weakened(raw) == [], "called the same test with its first run")
    say(change(ours=ours) != [], "refused: a compared figure set aside as another test's")
    later = [*ours[1:], run(20, LINES[0], "2026-12-03")]
    say(book(d, measure(ours=[{**later[0], "value": 10, "quote": LINES[1]}, later[1]])).problems() != [], "refused: worse after its first run")
    gone = copy.copy(old)
    gone.records = {}
    say(gone.weakened(old) != [], "refused: a whole record dropped")

    # A record file that isn't TOML is said, not skipped.
    os.makedirs(os.path.join(d, drivers.RECORDS), exist_ok=True)
    with open(os.path.join(d, drivers.RECORDS, "bad.toml"), "w", encoding="utf-8") as fh:
        fh.write("title = " + json.dumps("x") + "\ncode = [")
    say(drivers.Book(d).problems() != [], "refused: a record that can't be read")


def run_all():
    wrong = []

    def say(ok, name):
        if not ok:
            wrong.append(name)
            print("WRONG", name)

    with tempfile.TemporaryDirectory() as d:
        tree(d)
        run_tests(d, say)
    print("drivers self-test:", "ok" if not wrong else f"{len(wrong)} wrong")
    return 1 if wrong else 0
