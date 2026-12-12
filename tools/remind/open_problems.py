"""docs/owner-open-problems.md's "Where it stands" column, read again from
docs/reminders.md (the list's rule: regenerate after each work block).

For each row of the list, its reminder decides:
- closed (`done ...` / `dropped ...`): the row leaves the list (said);
- open with a commit named in it (8 hex digits) or a **Built** / Fixed note:
  "built, waiting on his test";
- open with neither: "not fixed yet".

Rows are kept in their sections and order; nothing else in the file
changes.

Iterate: the list was first made by hand and went stale within a night
(rows built and committed still read "not fixed yet"); this reads the
state from the reminders themselves each time, so it can't drift.

Usage: python -I tools/remind/open_problems.py [--check]
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REMINDERS = ROOT / "docs" / "reminders.md"
LIST = ROOT / "docs" / "owner-open-problems.md"

BUILT = "built, waiting on his test"
OPEN = "not fixed yet"
COMMIT = re.compile(r"\b[0-9a-f]{8}\b")
# A row's own words that it is built and waits on his test ("Fixed in
# code", R219's and R540's way of saying it).
BUILT_WORDS = ("**Built", "**Fixed", "Fixed in code", "Fixed:")


def states(text):
    """Each reminder's id -> (open, built)."""
    out = {}
    for line in text.split("\n"):
        m = re.match(r"^\| (R\d+) \|", line)
        if not m:
            continue
        cells = line.rstrip().rstrip("|").split(" | ")
        status = cells[-1].strip()
        body = " | ".join(cells[:-3])
        is_open = status.startswith("open")
        built = bool(COMMIT.search(body)) or any(m in body for m in BUILT_WORDS)
        out[m.group(1)] = (is_open, built)
    return out


def regenerate(list_text, st):
    lines, gone = [], []
    for line in list_text.split("\n"):
        m = re.match(r"^\| (R\d+) \|", line)
        if not m or m.group(1) not in st:
            lines.append(line)
            continue
        is_open, built = st[m.group(1)]
        if not is_open:
            gone.append(m.group(1))
            continue
        head = line.rstrip().rstrip("|").rstrip()
        head = head[: head.rfind("|")]
        lines.append(f"{head}| {BUILT if built else OPEN} |")
    return "\n".join(lines), gone


def main():
    st = states(REMINDERS.read_text(encoding="utf-8"))
    old = LIST.read_text(encoding="utf-8")
    new, gone = regenerate(old, st)
    if "--check" in sys.argv:
        if new != old:
            print("docs/owner-open-problems.md is stale: run tools/remind/open_problems.py")
            return 1
        return 0
    with open(LIST, "w", encoding="utf-8", newline="\n") as f:
        f.write(new)
    n_built = new.count(f"| {BUILT} |")
    n_open = new.count(f"| {OPEN} |")
    print(f"{n_open} not fixed yet, {n_built} built and waiting on his test; left the list: {', '.join(gone) or 'none'}")
    return 0


def _selftest():
    # the column's words are words (2026-12-12: a list of markers put under
    # the same name printed the tuple into every built row)
    assert BUILT == "built, waiting on his test" and OPEN == "not fixed yet"
    rem = "\n".join(
        [
            "| R1 | a thing (d92299f2) | x | device-run | open |",
            "| R5 | Fixed in code; left: his check | x | device-run | open |",
            "| R2 | another | x | session | open |",
            "| R3 | old | x | session | done abcd1234 |",
            "| R4 | **Built** it | x | device-run | open |",
        ]
    )
    lst = "\n".join(
        [
            "| Row | What | Where |",
            "| R1 | one | not fixed yet |",
            "| R2 | two | built, waiting on his test |",
            "| R3 | three | not fixed yet |",
            "| R4 | four: a | b | not fixed yet |",
            "| R5 | five | not fixed yet |",
        ]
    )
    new, gone = regenerate(lst, states(rem))
    assert new.split("\n") == [
        "| Row | What | Where |",
        f"| R1 | one | {BUILT} |",
        f"| R2 | two | {OPEN} |",
        f"| R4 | four: a | b | {BUILT} |",
        f"| R5 | five | {BUILT} |",
    ], new
    assert gone == ["R3"]


if __name__ == "__main__":
    if "--selftest" in sys.argv:
        _selftest()
        print("ok")
        sys.exit(0)
    sys.exit(main())
