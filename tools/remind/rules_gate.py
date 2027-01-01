"""The hard rules, enforced before the tool call (CLAUDE.md rule 0).

    rules_gate.py bash a PreToolUse hook for Bash: checks `git commit` and `git
                                 push` (stdin: the hook's JSON) rules_gate.py
                                 spawn a PreToolUse hook for the tools that
                                 start another session or agent rules_gate.py
                                 commit-msg F git's commit-msg hook
                                 (tools/githooks) rules_gate.py pre-push git's
                                 pre-push hook (tools/githooks) rules_gate.py
                                 --self-test checks its own rules

2026-10-25, after a printed reminder was skipped and. A reminder prints and
can be skimmed; this refuses. Only Claude's tool calls pass through it: the
commands are never checked.

1. **Iterate, don't imitate** (rule 0): a commit holding code needs an
   `Iterate:` line in its message, at least MIN_TEXT characters: what Dell,
   Windows Mobile, Linux or the textbook does; the better way chosen; why
   it wins. A commit with no code may say `Iterate: n/a`.
2. **No attribution**: a commit message naming a co-author or a generator
   (`Co-Authored-By`, `Generated with`) is refused (the rule).
3. **ADR before code**: a commit touching a path in docs/adr-areas.md
   names at least one of its ADRs (`ADR-0034`).
4. **CI before push**: `git push` only when `cargo xtask ci` passed on
   exactly this HEAD with no tracked change (its stamp, target/ci-pass.txt).
   The emulator fork (`Drakey83/retropane-qemu`) has no `cargo xtask ci`: a
   push there is allowed only as a release (2026-10-26): a fast-forward of
   its release branch `retropane`, or a new `rp-v*` tag on a commit that
   branch already holds on GitHub; nothing forced, deleted or pushed to
   another branch (`fork_push_verdict`).
5. **One session**: starting another session or agent only when the
   latest message asks for one.
6. **Rule 0 reaches the build** (2026-11-14: core apps batch 1 surveyed
   modern apps, then built a 2005 baseline and filed every modern feature
   under "Later"): a commit touching an app's code (the registry,
   docs/design/app-scope.md) needs that app's sheet to carry a `## Build
   list` holding every item of the app's row in apps-and-packs.md's
   "Modernize" column, and every row `built` (with code paths that exist),
   `pending`, or `blocked:` naming a hardware limit, an `arch` line or an
   ruling. A heading with "Later" in it is refused: what waits is a
   blocked row with its blocker. `rules_gate.py scope --strict` (in `cargo
   xtask ci`, so before any push) refuses `pending` as well.

7. **Proof, not words** (2026-12-25; the `Iterate:` line of rule 1 only
   ever checked that words were there): a commit changing a driver names
   its record (`Record: <part>.<measure>`), and no commit removes a figure
   or loosens a comparison (tools/remind/drivers.py,
   docs/drivers/README.md).
8. **No way round git's hooks**: `--no-verify`, `core.hooksPath` or a
   cleared `CLAUDECODE` on a commit or push is refused.

The files a commit holds: those staged now, those named by a `git add` in
the same command, and with `-a` every tracked change; when they can't be
told, the strictest rule applies. A broken gate refuses, loudly.

Which repository: the one the command's git acts in, not the one this
script sits in. The PreToolUse hook always runs the main checkout's copy,
so a commit or push in a worktree (`git -C <dir>`, `cd <dir> && git ...`)
is judged by that worktree's HEAD, staged files and CI stamp
(`acting_dir`; until 2026-10-25 it read the main checkout's, and refused a
worktree push whose own CI had passed: reminder R48). Git's own hooks run
the worktree's copy and judge it already.
"""

import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
MIN_TEXT = 60
# git's options before its command: `-C <dir>`, `-c <key=value>` (a commit
# written `git -c user.name=x commit` in WSL once passed every rule,
# 2026-12-10), `--no-pager`, `--git-dir=`, `--work-tree=`, `--bare`
GITOPTS = r"(?:\s+(?:-C|-c)\s+(?:\"[^\"]*\"|'[^']*'|\S+)|\s+--(?:no-pager|bare|git-dir|work-tree)\S*)*"
CODE = re.compile(r"\.(rs|py|c|h|s|S|ld|toml|sh|ps1|json)$")
COMMIT = re.compile(r"(?:^|[;&|(]\s*|\s)git" + GITOPTS + r"\s+commit\b")
PUSH = re.compile(r"(?:^|[;&|(]\s*|\s)git" + GITOPTS + r"\s+push\b")
# `git worktree remove`: a worktree's local/ art folders are junctions to
# the main checkout's (xtask/src/localart.rs, R553), and a forced remove on
# Windows deletes through them: the wallpapers, icons, maps and concept art
# were emptied this way on 2026-12-06 and again on 2026-12-07 (R591).
# `cargo xtask worktree-remove` unlinks them first.
WORKTREE_REMOVE = re.compile(r"(?:^|[;&|(]\s*|\s)git" + GITOPTS + r"\s+worktree\s+remove\b")


# Ways past git's own hooks, where the staged files are judged.
AROUND = re.compile(
    r"\s--no-verify\b|core\.hooksPath|\bCLAUDECODE\s*=|-u\s+CLAUDECODE|unset\s+CLAUDECODE|env:CLAUDECODE", re.I
)


def around_verdict(command):
    """A refusal for a commit or push that switches git's hooks off, else
    None. Message text is not the shell's: `-m`'s words and heredocs are
    left out."""
    shell = without_heredocs(command)
    if not (COMMIT.search(shell) or PUSH.search(shell)):
        return None
    shell = re.sub(r"(\s-[a-zA-Z]*m\s*|--message[= ])(\"(?:[^\"\\]|\\.)*\"|'[^']*')", " ", shell)
    short = any(
        re.search(r"\s-[a-zA-Z]*n[a-zA-Z]*(\s|$)", m.group(1)) for m in re.finditer(r"\scommit\b([^;&|]*)", shell)
    )
    if AROUND.search(shell) or short:
        return (
            "this switches git's hooks off (--no-verify, core.hooksPath or CLAUDECODE), where the owner's "
            "rules are checked on the files really staged: fix what the hook refuses"
        )
    return None


def driver_verdict(paths, message, staged=False):
    """Rule 7: tools/remind/drivers.py's word on this commit."""
    here = os.path.dirname(os.path.abspath(__file__))
    if here not in sys.path:  # python -I leaves the script's folder out
        sys.path.insert(0, here)
    import drivers

    return drivers.gate(paths, message, REPO, staged)


# Never idle on runs (2026-12-06, and again 2026-12-07): a wait in the
# foreground (a loop that sleeps until a run ends, or a long sleep) holds
# the session while the emulator, CI or a build runs. Waits go in the
# background (run_in_background), and the work goes on beside them.
IDLE_LOOP = re.compile(r"\b(?:until|while)\b[^\n]*\bsleep\b", re.S)
LONG_SLEEP = re.compile(r"(?:^|[;&|(]\s*|\s)sleep\s+(\d+)")


HEREDOC = re.compile(r"<<-?\s*(['\"]?)(\w+)\1[^\n]*\n")


def without_heredocs(command):
    """`command` with every here-document's body taken out: text a program reads
    on stdin (an inline script, a commit message) is not the shell's, and
    prose in it ("until it doesn't... wait sleep the processor") was
    refused as a wait loop (2026-12-09, the R659 reminder's own words)."""
    out, at = [], 0
    for m in HEREDOC.finditer(command):
        if m.start() < at:
            continue
        out.append(command[at:m.end()])
        end = re.compile(r"^\s*" + re.escape(m.group(2)) + r"\s*$", re.M).search(command, m.end())
        at = end.end() if end else len(command)
    out.append(command[at:])
    return "".join(out)


def idle_verdict(command, background):
    """A refusal for a foreground wait on a run, else None."""
    if background:
        return None
    command = without_heredocs(command)
    long_sleep = any(int(n) >= 20 for n in LONG_SLEEP.findall(command))
    if IDLE_LOOP.search(command) or long_sleep:
        return (
            "Never idle on runs (the owner, 2026-12-06 and 2026-12-07): this waits in the "
            "foreground. Run the wait with run_in_background and keep working on the next "
            "task until its notification comes"
        )
    return None


def worktree_verdict(command):
    """A refusal for a plain `git worktree remove`, else None."""
    if WORKTREE_REMOVE.search(command):
        return (
            "Worktree art: `git worktree remove` deletes through the worktree's local/ "
            "junctions into the main checkout's art (R591, twice). Use "
            "`cargo xtask worktree-remove <path>`: it unlinks them, then removes the worktree"
        )
    return None
ADD = re.compile(r"(?:^|[;&|(]\s*|\s)git" + GITOPTS + r"\s+(?:add|mv|rm)\s+([^;&|]*)")
LINE = re.compile(r"Iterate:\s*(.*)", re.S)
ATTRIBUTION = re.compile(r"co-authored-by|generated with", re.I)
ADR_CITED = re.compile(r"ADR-0*(\d{1,4})\b")
GIT_C = re.compile(r"(?:^|[;&|(]\s*|\s)git\s+-C\s+(\"[^\"]*\"|'[^']*'|\S+)")
# a cd at the start, or after ; & | ( or a new line (a heredoc ends with
# one: 2026-11-27 a cd on the line after a heredoc was missed, the folder
# came out C:\ and the gate failed instead of judging the commit)
CD = re.compile(r"(?:^|[;&|(\n]\s*)cd\s+(\"[^\"]*\"|'[^']*'|[^\s;&|]+)")
# The repository the command being judged acts in (set by `hook`).
REPO = ROOT
ASKS_FOR_SPAWN = re.compile(
    r"\b(sessions?|agents?|subagents?|workflows?|fan[- ]?out|in parallel|fork)\b", re.I
)


def native(path):
    """A Git Bash path (`/c/Users/...`) as Windows' Python opens it; others
    unchanged; quotes dropped."""
    path = path.strip("'\"")
    m = re.match(r"^/([a-zA-Z])(/|$)", path)
    return f"{m.group(1).upper()}:/{path[3:]}" if m else path


HEREDOC = re.compile(r"<<-?\s*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\1")


def blank_heredocs(command):
    """`command` with every heredoc's body blanked (spaces, its new lines
    kept), the same length: text a heredoc feeds a program is data, not
    the shell's (2026-12-11: a Python string's `(cd $B && ...` was taken
    for a cd, and the gate failed on the folder `$B`)."""
    out = list(command)
    for m in HEREDOC.finditer(command):
        start = command.find("\n", m.end())
        if start < 0:
            continue
        end = re.compile(r"^\s*" + re.escape(m.group(2)) + r"\s*$", re.M).search(command, start + 1)
        stop = end.start() if end else len(command)
        for i in range(start + 1, stop):
            if out[i] != "\n":
                out[i] = " "
    return "".join(out)


def acting_dir(command, cwd):
    """Where the command's `git commit` or `git push` runs: the folder of a
    `git -C <dir>` on it, else the `cd`s before it (each from the last),
    else the hook's working directory, else this script's repository."""
    here = native(cwd) if cwd else ROOT
    act = COMMIT.search(command) or PUSH.search(command)
    end = act.start() if act else len(command)
    seg = command[act.start():act.end()] if act else ""
    m = GIT_C.search(seg)
    for c in CD.finditer(blank_heredocs(command)[:end]):
        # a folder named by a variable can't be followed: not judged
        if "$" in c.group(1):
            continue
        here = os.path.join(here, native(c.group(1)))
    if m:
        here = os.path.join(here, native(m.group(1)))
    return os.path.normpath(here)


def repo_of(folder):
    """The top of the repository holding `folder`."""
    out = subprocess.run(
        ["git", "-C", folder, "rev-parse", "--show-toplevel"],
        capture_output=True,
        text=True,
        timeout=10,
    )
    if out.returncode != 0:
        raise RuntimeError(f"{folder}: {out.stderr.strip()}")
    return out.stdout.strip()


def git(*args):
    out = subprocess.run(["git", *args], cwd=REPO, capture_output=True, text=True, timeout=10)
    if out.returncode != 0:
        raise RuntimeError(out.stderr.strip())
    return [l for l in out.stdout.splitlines() if l.strip()]


def files_in(command):
    """The paths this commit will hold, or None when they can't be told."""
    paths = set(git("diff", "--cached", "--name-only"))
    for m in ADD.finditer(command):
        args = [a.strip("'\"") for a in m.group(1).split() if not a.startswith("-")]
        if not args:
            continue
        paths.update(git("ls-files", "--modified", "--others", "--exclude-standard", "--", *args))
        paths.update(git("diff", "--name-only", "--", *args))
        paths.update(git("diff", "--cached", "--name-only", "--", *args))
    if commits_all(command):
        paths.update(git("diff", "--name-only"))
    return paths


def commits_all(command):
    """True when the command's `git commit` has `-a`/`--all` among its
    flags. Only the words before its message count (`-m`, `-F`,
    `--message`, `--file`): a message word such as `-rphalfmodels` read as
    an `-a` once held every tracked change in the commit, another
    session's code with it (2026-11-26, a docs-only commit refused)."""
    for m in re.finditer(r"\scommit\b([^;&|]*)", command):
        for word in m.group(1).split():
            if word == "--all" or re.fullmatch(r"-[a-zA-Z]*a[a-zA-Z]*", word):
                return True
            if word.startswith(("--message", "--file")) or re.fullmatch(r"-[a-zA-Z]*[mF]", word):
                break  # the message follows: its words are not flags
            if not word.startswith("-"):
                break  # a path or the message's start: no flags after it
    return False


def areas():
    """docs/adr-areas.md's rows: (path prefix, set of ADR numbers)."""
    rows = []
    path = os.path.join(REPO, "docs", "adr-areas.md")
    if not os.path.exists(path):  # a branch from before the table moved
        path = os.path.join(ROOT, "docs", "adr-areas.md")
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) == 2 and "/" in cells[0] and re.fullmatch(r"[\d, ]+", cells[1]):
                rows.append((cells[0], {int(n) for n in cells[1].split(",") if n.strip()}))
    return rows


def adrs_needed(paths, rows):
    """For each touched path in an ADR-decided area, its ADR set."""
    need = {}
    for p in paths:
        best = max((r for r in rows if p.startswith(r[0])), key=lambda r: len(r[0]), default=None)
        if best:
            need[p] = best[1]
    return need


MSG_FILE = re.compile(r"\scommit\b[^;&|]*?\s(?:-[a-zA-Z]*F|--file)(?:\s+|=)(\"[^\"]*\"|'[^']*'|[^\s;&|]+)")


def message_file(command):
    """The text of the file a `git commit -F <file>` takes its message from
    (a WSL path `/mnt/c/...` read as `C:/...`), "" when it names none or
    `-` (stdin: a heredoc in the command itself), None when it can't be
    read (then the commit is refused: its message can't be checked). Only
    the shell's own words count: a script fed on stdin that mentions
    `git commit -F <file>` names no file (2026-12-10, the gate's own edit
    refused)."""
    m = MSG_FILE.search(without_heredocs(command))
    if not m:
        return ""
    path = m.group(1).strip("\"'")
    if path == "-":
        return ""
    wsl = re.match(r"/mnt/([a-zA-Z])/(.*)", path) or re.match(r"/([a-zA-Z])/(.*)", path)
    if wsl:
        path = f"{wsl.group(1).upper()}:/{wsl.group(2)}"
    try:
        with open(path, encoding="utf-8") as fh:
            return fh.read()
    except OSError:
        return None


def commit_verdict(command, paths, rows, shell=True):
    """None to allow, or the reason to refuse. `shell`: `command` is a
    shell command (its -F file read too), not git's message text (whose
    words may mention -F without naming a file)."""
    filed = message_file(command) if shell else ""
    if filed is None:
        return "the commit's message file can't be read here, so its rules can't be checked: give the message with -m or a heredoc (-F -)"
    command = command + "\n" + filed
    m = LINE.search(command)
    text = m.group(1).strip().strip("\"'") if m else ""
    has_code = paths is None or any(CODE.search(p) for p in paths)
    if ATTRIBUTION.search(command):
        return "the message names a co-author or a generator (the owner's rule: commit messages carry only the change)"
    if not m:
        return (
            "rule 0: the message has no `Iterate:` line. Add `Iterate: <what Dell, WM, Linux or the "
            "textbook does>; <the better way chosen>; <why it wins>` (design it that way first if it wasn't)"
        )
    if text.lower().startswith("n/a"):
        if has_code:
            return "rule 0: `Iterate: n/a` is only for commits with no code, and this one holds code"
    elif len(text) < MIN_TEXT:
        return f"rule 0: the `Iterate:` line is too short ({len(text)} characters, at least {MIN_TEXT})"
    if paths is not None:
        cited = {int(n) for n in ADR_CITED.findall(command)}
        missing = {p: s for p, s in adrs_needed(paths, rows).items() if not s & cited}
        if missing:
            p, s = sorted(missing.items())[0]
            names = ", ".join(f"ADR-{n:04}" for n in sorted(s))
            return (
                f"ADR before code: {p} is decided by {names} (docs/adr-areas.md); read its numbered "
                f"rules, check the change against them, and name the ADR in the message"
            )
    if paths is not None and has_code:
        reason = scope_verdict(paths)
        if reason:
            return reason
    return None


# Rule 6: Rule 0 reaches the build (scope).
STATUS_BLOCKED = re.compile(r"^blocked:\s*(hardware|arch\s*\d+|owner\s+\d{4}-\d{2}-\d{2}).{20,}", re.I)


def norm(text):
    return re.sub(r"\s+", " ", text.strip().lower())


def table_rows(lines):
    """A markdown table's body rows as cell lists (the header and rule skipped)."""
    out = []
    for line in lines:
        t = line.strip()
        if not t.startswith("|"):
            if out or t:
                if out:
                    break
            continue
        cells = [c.strip() for c in t.strip("|").split("|")]
        if all(re.fullmatch(r":?-{3,}:?", c) for c in cells):
            continue
        out.append(cells)
    return out[1:] if out else []


def read(path):
    with open(os.path.join(REPO, path), encoding="utf-8") as fh:
        return fh.read()


def scope_registry():
    """docs/design/app-scope.md: [(app, sheet, [code prefixes])]."""
    try:
        text = read("docs/design/app-scope.md")
    except OSError:
        return []
    lines = text.splitlines()
    start = next((i for i, l in enumerate(lines) if l.startswith("## Registry")), None)
    if start is None:
        return []
    rows = []
    for cells in table_rows(lines[start + 1 :]):
        if len(cells) >= 3:
            prefixes = [p.strip(" `") for p in cells[2].split(",") if p.strip(" `")]
            rows.append((cells[0], cells[1].strip(" `"), prefixes))
    return rows


def modern_items(app):
    """The app's items in apps-and-packs.md's "Modernize" column."""
    for line in read("docs/design/apps-and-packs.md").splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) == 3 and norm(cells[0]) == norm(app):
            return [norm(i) for i in cells[2].split(";") if i.strip()]
    return []


def row_problems(app, sheet, item, status, code, strict):
    """A build-list or parity row's status checked: built names code that
    exists; pending only outside strict; blocked names its blocker."""
    bad = []
    st = status.strip().lower()
    if st == "built":
        paths = [c.strip(" `") for c in code.split(",") if c.strip(" `")]
        if not paths:
            bad.append(f"{app}: \"{item}\" is built but names no code")
        for c in paths:
            if not os.path.exists(os.path.join(REPO, c.split("#")[0].split(":")[0])):
                bad.append(f"{app}: \"{item}\" names code {c} that does not exist")
    elif st == "pending":
        if strict:
            bad.append(f"{app}: \"{item}\" is still pending (build it, or block it with its named blocker)")
    elif not STATUS_BLOCKED.match(status.strip()):
        bad.append(
            f"{app}: \"{item}\" has status \"{status}\"; only built, pending, or "
            "\"blocked: hardware|arch N|owner YYYY-MM-DD <why, 20+ characters>\""
        )
    return bad


def parity_problems(app, sheet, lines, strict):
    """The rule since 2026-10-16, repeated 2026-12-11: the sheet's `## WM
    parity` table lists what the Windows Mobile counterpart offered, a
    row each, each built, pending or blocked."""
    start = next((i for i, l in enumerate(lines) if l.strip().lower() == "## wm parity"), None)
    if start is None:
        return [
            f"{app}: {sheet} has no `## WM parity` table (every feature and piece of information "
            "its Windows Mobile counterpart offered, a row each: the owner's rule since 2026-10-16)"
        ]
    rows = table_rows(lines[start + 1 :])
    if not rows:
        return [f"{app}: {sheet}'s `## WM parity` table has no rows"]
    bad = []
    for cells in rows:
        if len(cells) < 4:
            bad.append(f"{app}: WM parity row too short: {cells}")
            continue
        bad += row_problems(app, sheet, cells[0], cells[2], cells[3], strict)
    return bad


def scope_problems(app, sheet, strict):
    """The reasons app's sheet fails rule 6 (empty when it passes)."""
    try:
        text = read(sheet)
    except OSError:
        return [f"{app}: its sheet {sheet} is missing"]
    lines = text.splitlines()
    bad = []
    for l in lines:
        if l.startswith("#") and "later" in l.lower():
            bad.append(f"{app}: {sheet} has a \"Later\" heading ({l.strip()}); what waits is a `blocked:` row naming its blocker")
    start = next((i for i, l in enumerate(lines) if l.strip().lower() == "## build list"), None)
    if start is None:
        return bad + [f"{app}: {sheet} has no `## Build list` table"]
    rows = table_rows(lines[start + 1 :])
    froms = set()
    for cells in rows:
        if len(cells) < 4:
            bad.append(f"{app}: build list row too short: {cells}")
            continue
        item, source, status, code = cells[0], cells[1], cells[2], cells[3]
        for part in source.split(";"):
            m = re.match(r"\s*apps-and-packs:\s*(.+)", part, re.I)
            if m:
                froms.add(norm(m.group(1)))
        bad += row_problems(app, sheet, item, status, code, strict)
    for want in modern_items(app):
        if want not in froms:
            bad.append(f"{app}: apps-and-packs.md plans \"{want}\" and the build list has no row from it")
    return bad + parity_problems(app, sheet, lines, strict)


# Code that is an app or an OS feature with a Windows Mobile counterpart:
# a commit touching it needs its row in app-scope.md's registry (Wireless
# shipped with none, 2026-12-11, and no rule reached it).
# Where apps live: their own programs under apps/ since 2026-11-14, and
# Weather's page in the shell. shell/core/src/apps/ is the organiser's
# shared store and reminders, not an app (it refused Wireless's commit,
# 2026-12-11).
APP_ROOTS = ("apps/", "shell/core/src/weather_app.rs")
NOT_APPS = ("apps/api/", "apps/README.md")


def unregistered(paths, reg):
    """The app paths in `paths` no registry row covers."""
    out = []
    for p in sorted(paths or ()):
        if p.startswith(NOT_APPS) or not p.startswith(APP_ROOTS):
            continue
        if not any(p.startswith(x) for _, _, prefixes in reg for x in prefixes):
            out.append(p)
    return out


def scope_verdict(paths, strict=False):
    """None, or the reason a commit touching paths breaks rule 6."""
    reg = scope_registry()
    hit = [
        (app, sheet)
        for app, sheet, prefixes in reg
        if paths is None or strict or any(p.startswith(x) for p in paths for x in prefixes)
    ]
    bad = [
        f"{p} is an app's code with no row in docs/design/app-scope.md's registry (its sheet, "
        "WM parity table included, comes first)"
        for p in unregistered(paths, reg)
    ]
    for app, sheet in hit:
        bad += scope_problems(app, sheet, strict)
    if not bad:
        return None
    more = f" (and {len(bad) - 3} more)" if len(bad) > 3 else ""
    return "rule 0 reaches the build: " + "; ".join(bad[:3]) + more


def is_backup_ref(ref):
    """A backup branch: `backup/...` (2026-11-17)."""
    ref = ref.lstrip("+")
    return ref.startswith("backup/") or ref.startswith("refs/heads/backup/")


def push_verdict(head, clean, stamp, dests=None):
    """`dests`: the remote refs the push writes (None: not known). A backup
    stamp (`cargo xtask ci --backup`: every step enforced but the app
    scope, reported only; the ruling 2026-11-17) lets a push through
    only to `backup/...` branches."""
    if stamp is None:
        return "CI before push: `cargo xtask ci` has not passed here (no target/ci-pass.txt)"
    s_head, s_state = stamp[0], stamp[1]
    if s_head != head:
        return f"CI before push: CI last passed on {s_head[:8]}, HEAD is {head[:8]}: run `cargo xtask ci` again"
    if s_state != "clean" or not clean:
        return "CI before push: CI passed with tracked changes uncommitted, or there are some now: commit, then run `cargo xtask ci`"
    if len(stamp) > 2 and stamp[2] == "backup" and (not dests or not all(is_backup_ref(d) for d in dests)):
        return "CI before push: this commit passed `cargo xtask ci --backup` (the app scope reported, not enforced): it goes only to `backup/...` branches, named in the push (`origin HEAD:backup/<name>`); anything else needs a full `cargo xtask ci`"
    return None


def push_dests(words):
    """The remote refs a push command's words name (after the remote)."""
    specs = [w for w in words if not w.startswith("-")][1:]
    return [s.partition(":")[2] or s for s in specs]


FORK_URL = re.compile(r"github\.com[/:]Drakey83/retropane-qemu(\.git)?/?$", re.I)
RELEASE_BRANCH = "refs/heads/retropane"
RELEASE_TAG = re.compile(r"^(refs/tags/)?rp-v\d+\.\d+\.\d+$")


REDIRECT = re.compile(r"(?<!\S)\d*(?:>&\d+|>>?\s*[^\s;&|]+|<\s*[^\s;&|]+)")


def push_words(command):
    """The words after the command's push (to its end or the next `;`,
    `&` or `|`)."""
    m = PUSH.search(command)
    # Redirections (`2>&1`, `> log`, `<in`) are the shell's, never a push's
    # refspec: dropped before the cut at `&`, or `2>&1` left `2>` as a
    # destination and refused a backup push (2026-11-19).
    rest = REDIRECT.sub(" ", command[m.end():])
    rest = re.split(r"[;&|]", rest, maxsplit=1)[0]
    return [w.strip("'\"") for w in rest.split()]


def fork_push_verdict(words, remote_url, remote_head, remote_has_tag, is_ancestor, resolve):
    """A push to the emulator fork, judged as a release: None (not the
    fork) or "" to allow, else the reason to refuse. `words` follow the
    push; `remote_head` is the remote's release branch; `remote_has_tag`,
    `is_ancestor(a, b)` and `resolve(rev)` (a commit, or None) ask git."""
    if not FORK_URL.search(remote_url or ""):
        return None  # not the fork: the CI rule decides
    if any(w.startswith("-") for w in words):
        return "fork push: no options (force, delete, mirror, all, tags): name the remote and what to push"
    if len(words) < 2:
        return "fork push: name the remote and exactly what to push (the release branch or an rp-v* tag)"
    for spec in words[1:]:
        if spec.startswith("+"):
            return f"fork push: `{spec}` forces: only fast-forwards"
        src, _, dst = spec.partition(":")
        dst = dst or src
        if RELEASE_TAG.match(src) and RELEASE_TAG.match(dst) and src.split("/")[-1] == dst.split("/")[-1]:
            tag = dst.split("/")[-1]
            target = resolve(f"refs/tags/{tag}^{{}}")
            if target is None:
                return f"fork push: no local tag {tag}"
            if remote_has_tag(tag):
                return f"fork push: {tag} is already published (a release is never moved)"
            if remote_head is None or not is_ancestor(target, remote_head):
                return f"fork push: {tag} is on a commit the release branch doesn't hold yet: push the branch first"
            continue
        if dst in ("retropane", RELEASE_BRANCH):
            commit = resolve(src)
            if commit is None:
                return f"fork push: `{src}` names no commit"
            if remote_head is not None and not is_ancestor(remote_head, commit):
                return "fork push: not a fast-forward of the release branch"
            continue
        return f"fork push: `{spec}`: only the release branch `retropane` or an rp-v* tag"
    return ""


def read_stamp():
    try:
        with open(os.path.join(REPO, "target", "ci-pass.txt"), encoding="utf-8") as fh:
            parts = fh.read().split()
        return tuple(parts[:3]) if len(parts) >= 2 else None
    except OSError:
        return None


# Sessions or agents one "yes" of the allows (2026-10-31).
SPAWN_MAX = 5
SPAWN_TOOLS = (
    "Agent",
    "Workflow",
    "mcp__ccd_session__start_session",
    "mcp__ccd_session__hand_off_to_session",
)


def owner_and_spawns(transcript):
    """The latest message in the session's transcript, and how many sessions or
    agents were started since. The message is one typed between turns, or
    one the user sent while Claude was working: the app records that as a
    `queued_command` attachment from a human, which tool output can't make
    (2026-10-31; the mid-task had been refused, the gate reading only
    between-turn messages). A start refused (its result an error) doesn't
    count."""
    last = None
    started = {}
    with open(transcript, encoding="utf-8") as fh:
        for line in fh:
            try:
                o = json.loads(line)
            except ValueError:
                continue
            a = o.get("attachment") if o.get("type") == "attachment" else None
            if isinstance(a, dict) and a.get("type") == "queued_command":
                prompt = a.get("prompt")
                if (a.get("origin") or {}).get("kind") == "human" and isinstance(prompt, str) and prompt.strip():
                    last, started = prompt, {}
                continue
            c = (o.get("message") or {}).get("content")
            if o.get("type") == "assistant" and isinstance(c, list):
                for x in c:
                    if (
                        isinstance(x, dict)
                        and x.get("type") == "tool_use"
                        and x.get("name") in SPAWN_TOOLS
                        and not is_card(x.get("name"), x.get("input"))
                    ):
                        started[x.get("id")] = True
                continue
            if o.get("type") != "user" or o.get("isMeta"):
                continue
            if isinstance(c, list):
                for x in c:
                    if isinstance(x, dict) and x.get("type") == "tool_result" and x.get("is_error"):
                        started.pop(x.get("tool_use_id"), None)
            texts = [c] if isinstance(c, str) else [
                x.get("text", "") for x in (c or []) if isinstance(x, dict) and x.get("type") == "text"
            ]
            texts = [t for t in texts if t.strip() and not t.lstrip().startswith("<")]
            if texts:
                last, started = "\n".join(texts), {}
    return last, len(started)


# A reply that turns a question down (the buttons and words).
DECLINES = re.compile(r"^\s*(no\b|not now|not yet|later|do it here|here\b|keep\b|stop\b|cancel|skip)", re.I)
QUESTION_TOOLS = ("mcp__ccd_turn__wrap_up", "AskUserQuestion")


def answered_question(transcript):
    """The question the latest message answers: the text of the last wrap_up
    ask (with its buttons) or AskUserQuestion before it, or ""."""
    asked, answered = "", ""
    with open(transcript, encoding="utf-8") as fh:
        for line in fh:
            try:
                o = json.loads(line)
            except ValueError:
                continue
            a = o.get("attachment") if o.get("type") == "attachment" else None
            if isinstance(a, dict) and a.get("type") == "queued_command":
                if (a.get("origin") or {}).get("kind") == "human":
                    answered = asked
                continue
            c = (o.get("message") or {}).get("content")
            if o.get("type") == "assistant" and isinstance(c, list):
                for x in c:
                    if isinstance(x, dict) and x.get("type") == "tool_use" and x.get("name") in QUESTION_TOOLS:
                        asked = json.dumps(x.get("input") or {})
                continue
            if o.get("type") != "user" or o.get("isMeta"):
                continue
            texts = [c] if isinstance(c, str) else [
                x.get("text", "") for x in (c or []) if isinstance(x, dict) and x.get("type") == "text"
            ]
            if [t for t in texts if t.strip() and not t.lstrip().startswith("<")]:
                answered = asked
    return answered


def last_owner_message(transcript):
    """The owner's latest message in the session's transcript."""
    return owner_and_spawns(transcript)[0]


def is_card(tool, tool_input):
    """A session proposal card: `start_session` with initiation `own_initiative`
    starts nothing; the user clicks it to start (the click is the go).
    2026-11-20, and 2026-11-24, the card refused by this gate. A card is
    always allowed and never counted."""
    return (
        tool == "mcp__ccd_session__start_session"
        and isinstance(tool_input, dict)
        and tool_input.get("initiation") == "own_initiative"
        and not tool_input.get("proposal_id")
    )


def spawn_verdict(message, started=0, question=""):
    """`question`: what the message answers (answered_question). 2026-11-17 and
    again 2026-11-18 (the button answering was refused): a yes to a question
    that offers a session is the go, whatever the button's words."""
    if message is None:
        return "one session: the owner's latest message couldn't be read"
    said_yes_to_session = bool(question) and ASKS_FOR_SPAWN.search(question) is not None and not DECLINES.search(message)
    if not ASKS_FOR_SPAWN.search(message) and not said_yes_to_session:
        return (
            "one session (the owner's hard rule, credits): another session or agent only when his "
            "latest message asks for one; do the work here"
        )
    if started >= SPAWN_MAX:
        return (
            f"one session: {started} sessions or agents started since the owner's last go "
            f"(at most {SPAWN_MAX}); ask him for a fresh yes"
        )
    return None


def deny(reason):
    print(json.dumps({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": "Refused by the owner's hard rules (tools/remind/rules_gate.py): " + reason,
        }
    }))


def remote_ref(remote, ref):
    """What `remote` has at `ref` on the server (GitHub), or None."""
    out = subprocess.run(
        ["git", "ls-remote", remote, ref], cwd=REPO, capture_output=True, text=True, timeout=60
    )
    if out.returncode != 0:
        raise RuntimeError(out.stderr.strip())
    line = out.stdout.split("\n")[0].split()
    return line[0] if line else None


def resolve(rev):
    out = subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", rev], cwd=REPO, capture_output=True, text=True, timeout=10
    )
    return out.stdout.strip() or None


def hook(mode):
    data = json.load(sys.stdin)
    if mode == "spawn":
        if is_card(data.get("tool_name"), data.get("tool_input")):
            return
        try:
            msg, started = owner_and_spawns(data.get("transcript_path") or "")
            question = answered_question(data.get("transcript_path") or "")
        except OSError:
            msg, started, question = None, 0, ""
        reason = spawn_verdict(msg, started, question)
        if reason:
            deny(reason)
        return
    command = (data.get("tool_input") or {}).get("command") or ""
    reason = idle_verdict(command, bool((data.get("tool_input") or {}).get("run_in_background")))
    if reason:
        deny(reason)
        return
    reason = worktree_verdict(command)
    if reason:
        deny(reason)
        return
    if not (COMMIT.search(command) or PUSH.search(command)):
        return
    reason = around_verdict(command)
    if reason:
        deny(reason)
        return
    global REPO
    REPO = repo_of(acting_dir(command, data.get("cwd")))
    if COMMIT.search(command):
        try:
            paths = files_in(command)
        except Exception:
            paths = None
        reason = commit_verdict(command, paths, areas()) or driver_verdict(
            paths, command + "\n" + (message_file(command) or "")
        )
        if reason:
            deny(reason)
    if PUSH.search(command):
        words = push_words(command)
        remote = next((w for w in words if not w.startswith("-")), "origin")
        try:
            url = git("remote", "get-url", remote)[0]
        except RuntimeError:
            url = ""
        if FORK_URL.search(url):
            reason = fork_push_verdict(
                words,
                url,
                remote_ref(remote, RELEASE_BRANCH),
                lambda tag: remote_ref(remote, f"refs/tags/{tag}") is not None,
                lambda a, b: subprocess.run(
                    ["git", "merge-base", "--is-ancestor", a, b], cwd=REPO, timeout=10
                ).returncode
                == 0,
                resolve,
            )
            if reason:
                deny(reason)
            return
        head = git("rev-parse", "HEAD")[0]
        clean = not git("status", "--porcelain", "--untracked-files=no")
        reason = push_verdict(head, clean, read_stamp(), push_dests(words))
        if reason:
            deny(reason)


def self_test():
    long = "Linux ships one upscale table; ours is least-squares per scale, measured on the X51v"
    # a message in a file (-F), a WSL path read as Windows'
    import tempfile
    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as fh:
        fh.write(f"fix\n\nIterate: {long}\n")
        good = fh.name.replace("\\", "/")
    wslpath = "/mnt/" + good[0].lower() + good[2:]
    filed = [
        (f"git commit -q -F {good}", True),
        (f"wsl -- bash -c 'git -c a=b commit -q -F {wslpath}'", True),
        ("git commit -F /nowhere/msg.txt", False),
        ("git commit -q -F - <<'EOF'\nfix\nEOF", False),
    ]
    filed_bad = 0
    # git's own hook gives the message text: a -F in its words is prose;
    # and a script on stdin that mentions one names no file
    if commit_verdict(f"use git commit -F <file>\n\nIterate: {long}", {"x.rs"}, [], shell=False) is not None:
        filed_bad += 1
        print("WRONG: a message mentioning -F read as a file")
    script = f"python - <<'PY'\ns = 'git commit -F <file>'\nPY\ngit commit -q -m 'x\n\nIterate: {long}'"
    if commit_verdict(script, {"x.rs"}, []) is not None:
        filed_bad += 1
        print("WRONG: a script's text read as the shell's -F")
    for cmd, want in filed:
        if (commit_verdict(cmd, {"drivers/x.rs"}, []) is None) != want:
            filed_bad += 1
            print("WRONG -F:", cmd)
    os.unlink(good)
    rows = [("drivers/mbx-display/", {22, 34}), ("drivers/mved/", {25})]
    commits = [
        ('git commit -m "fix"', {"drivers/x.rs"}, False),
        (f'git commit -m "fix\n\nIterate: {long}"', {"drivers/x.rs"}, True),
        ('git commit -m "x\n\nIterate: too short"', {"drivers/x.rs"}, False),
        ('git commit -m "docs\n\nIterate: n/a (docs only)"', {"docs/a.md"}, True),
        ('git commit -m "docs\n\nIterate: n/a"', {"docs/a.md", "tools/t.py"}, False),
        ('git commit -m "Iterate: n/a"', None, False),
        (f'git commit -m "x\n\nIterate: {long}\n\nCo-Authored-By: someone"', {"a.rs"}, False),
        (f'git commit -m "x\n\nIterate: {long}\n\nGenerated with a tool"', {"a.rs"}, False),
        # ADR before code: an area's file needs one of its ADRs named.
        (f'git commit -m "x\n\nIterate: {long}"', {"drivers/mbx-display/src/a.rs"}, False),
        (f'git commit -m "x (ADR-0034)\n\nIterate: {long}"', {"drivers/mbx-display/src/a.rs"}, True),
        (f'git commit -m "x (ADR-0025)\n\nIterate: {long}"', {"drivers/mbx-display/src/a.rs"}, False),
        (f'git commit -m "x ADR-0034\n\nIterate: {long}"', {"drivers/mbx-display/a.rs", "drivers/mved/b.rs"}, False),
        (f'git commit -m "x ADR-0034 ADR-0025\n\nIterate: {long}"', {"drivers/mbx-display/a.rs", "drivers/mved/b.rs"}, True),
        ('git commit -m "d\n\nIterate: n/a"', {"docs/adr-areas.md"}, True),
    ]
    bad = 0
    for cmd, paths, allow in commits:
        got = commit_verdict(cmd, paths, rows) is None
        if got != allow:
            bad += 1
            print("WRONG commit:", repr(cmd[:60]), paths, "allowed" if got else "refused")
    # `-a` only among the flags before the message (2026-11-26: the word
    # `-rphalfmodels` in a docs commit's message was read as `-a`)
    for cmd, want in [
        ('git commit -q -m "x -rphalfmodels y"', False),
        ('git commit -m "runs -a lot"', False),
        ('git commit -q --message="-a"', False),
        ("git commit -q -F - <<EOF", False),
        ("git commit --amend -m x", False),
        ('git commit -am "msg"', True),
        ('git commit -a -m "msg"', True),
        ("git commit --all -m msg", True),
        ("git commit -qa -F f.txt", True),
        ("echo; git commit -v -a", True),
    ]:
        if commits_all(" " + cmd) != want:
            bad += 1
            print("WRONG -a:", cmd)
    for cmd in ['grep -n "git commit" notes.txt', "ls", "git status"]:
        if COMMIT.search(cmd) or PUSH.search(cmd):
            bad += 1
            print("WRONG: matched", cmd)
    if (
        not COMMIT.search("cd x && git -C . commit -q -m y")
        or not PUSH.search("git push origin main")
        # A quoted folder with a space once let a push past the patterns.
        or not PUSH.search('git -C "C:/a b/wt" push origin x')
        or not COMMIT.search("git -C 'C:/a b' commit -m y")
        # git's -c options once hid a commit from every rule (2026-12-10)
        or not COMMIT.search("wsl -- bash -c 'cd x && git -c user.name=a -c user.email=b commit -q -m y'")
        or not COMMIT.search("git --no-pager -c a=b commit -m y")
        or not PUSH.search("git -c http.x=y push fork rp-v1")
    ):
        bad += 1
        print("WRONG: missed a commit or push")
    pushes = [
        (("a" * 40, True, ("a" * 40, "clean")), True),
        (("a" * 40, True, ("b" * 40, "clean")), False),
        (("a" * 40, False, ("a" * 40, "clean")), False),
        (("a" * 40, True, ("a" * 40, "dirty")), False),
        (("a" * 40, True, None), False),
        # A backup pass (2026-11-17): backup/... branches only.
        (("a" * 40, True, ("a" * 40, "clean", "backup"), ["backup/x"]), True),
        (("a" * 40, True, ("a" * 40, "clean", "backup"), ["refs/heads/backup/x"]), True),
        (("a" * 40, True, ("a" * 40, "clean", "backup"), ["backup/x", "main"]), False),
        (("a" * 40, True, ("a" * 40, "clean", "backup"), ["fix/x"]), False),
        (("a" * 40, True, ("a" * 40, "clean", "backup"), []), False),
        (("a" * 40, True, ("a" * 40, "clean", "backup"), None), False),
        (("a" * 40, True, ("a" * 40, "clean"), ["main"]), True),
    ]
    if push_dests(push_words("git push origin HEAD:backup/x 2>&1 | tail -4")) != ["backup/x"] or push_dests(push_words("git push origin fix/y > log.txt 2> err")) != ["fix/y"]:
        bad += 1
        print("WRONG push_words: a redirection read as a push destination")
    if push_dests(["origin", "HEAD:backup/x", "-u"]) != ["backup/x"] or push_dests(["origin", "fix/y"]) != ["fix/y"]:
        bad += 1
        print("WRONG push_dests")
    # Which repository: the git -C folder, the cds before the git command
    # (chained, relative to the last), the hook's folder, Git Bash paths.
    dirs = [
        ("git push origin x", "C:/r", "C:/r"),
        ("git -C /c/Users/a/wt push origin x", "C:/r", "C:/Users/a/wt"),
        ('git -C "C:/a b/wt" push', "C:/r", "C:/a b/wt"),
        ("cd /c/Users/a/wt && git push origin x", "C:/r", "C:/Users/a/wt"),
        ("cd a && cd b && git commit -m x", "C:/r", "C:/r/a/b"),
        ("git push origin x && cd /c/elsewhere", "C:/r", "C:/r"),
        ("cd /c/w && git -C ../v commit -m x", "C:/r", "C:/v"),
        ("x <<E\ny\nE\ncd a && echo; cd .. ; git commit -m x", "C:/r", "C:/r"),
        ("python - <<E\nE\ncd /c/w\ngit push", "C:/r", "C:/w"),
        # a heredoc's body is data: its cd is not the shell's (2026-12-11)
        ("python - <<'P'\ns = '(cd $B && x)'\nP\ngit commit -m x", "C:/r", "C:/r"),
        ("python - <<P\n  cd /c/inside\nP\ncd /c/w && git commit -m x", "C:/r", "C:/w"),
        ("cd $HOME/x && git commit -m y", "C:/r", "C:/r"),
        ("git push", None, ROOT),
    ]
    for cmd, cwd, want in dirs:
        got = acting_dir(cmd, cwd)
        if os.path.normcase(got) != os.path.normcase(os.path.normpath(want)):
            bad += 1
            print("WRONG folder:", cmd, "->", got)
    for args_, allow in pushes:
        head, clean, stamp = args_[:3]
        if (push_verdict(*args_) is None) != allow:
            bad += 1
            print("WRONG push:", head[:4], clean, stamp)
    # The emulator fork: releases only (a fast-forward of `retropane`, a new
    # rp-v* tag on a commit it holds), judged on a fake history c1 <- c2.
    fork = "https://github.com/Drakey83/retropane-qemu.git"
    commits_ = {"c1": "c1", "c2": "c2", "refs/tags/rp-v0.31.0^{}": "c2", "refs/tags/rp-v0.32.0^{}": "c3"}
    anc = lambda a, b: a == b or (a, b) == ("c1", "c2")
    published = lambda tag: tag == "rp-v0.30.0"
    forks = [
        (["fork", "c2:refs/heads/retropane"], "c1", True),
        (["fork", "c2:retropane"], "c1", True),
        (["fork", "c1:refs/heads/retropane"], "c2", False),  # backwards
        (["fork", "+c2:refs/heads/retropane"], "c1", False),
        (["-f", "fork", "c2:refs/heads/retropane"], "c1", False),
        (["fork", "--delete", "retropane"], "c1", False),
        (["fork", "c2:refs/heads/rp-next"], "c1", False),
        (["fork", "rp-v0.31.0"], "c2", True),
        (["fork", "rp-v0.31.0"], "c1", False),  # the branch not pushed yet
        (["fork", "rp-v0.32.0"], "c2", False),  # a tag off the branch
        (["fork", "rp-v0.30.0"], "c2", False),  # already published
        (["fork", "rp-v0.31.0:rp-v0.99.0"], "c2", False),
        (["fork"], "c2", False),
        (["--tags", "fork"], "c2", False),
    ]
    for words, head, allow in forks:
        got = fork_push_verdict(words, fork, head, published, anc, commits_.get) in (None, "")
        if got != allow:
            bad += 1
            print("WRONG fork push:", words, head, "allowed" if got else "refused")
    os_url = "https://github.com/Drakey83/retropane-os.git"
    if fork_push_verdict(["origin", "x"], os_url, None, published, anc, commits_.get) is not None:
        bad += 1
        print("WRONG: the fork's rule judged another repository")
    if push_words("cd /c/q && git " + "push fork rp-v0.31.0 && echo ok") != ["fork", "rp-v0.31.0"]:
        bad += 1
        print("WRONG: push words")
    spawns = [
        ("Yes, build hard-rule checks 1-4 now.", False),
        ("start a side session for the CF card work", True),
        ("use a workflow to fan out the review", True),
        ("run it with subagents", True),
        ("go soak", False),
        (None, False),
    ]
    for msg, allow in spawns:
        if (spawn_verdict(msg) is None) != allow:
            bad += 1
            print("WRONG spawn:", msg)
    offer = '{"ask": "Start 7c, in a fresh session?", "actions": [{"label": "Start 7c fresh"}]}'
    if spawn_verdict("Start 7c fresh", 0, offer) is not None:
        bad += 1
        print("WRONG spawn: a yes to a session question refused")
    if spawn_verdict("Not now", 0, offer) is None or spawn_verdict("Do it here", 0, offer) is None:
        bad += 1
        print("WRONG spawn: a no to a session question allowed")
    if spawn_verdict("Build kit 92", 0, '{"ask": "Build kit 92 next?"}') is None:
        bad += 1
        print("WRONG spawn: a yes to a question with no session allowed")
    if spawn_verdict("start a new session", SPAWN_MAX - 1) is not None:
        bad += 1
        print("WRONG spawn: the fifth start refused")
    card = {"initiation": "own_initiative", "title": "x", "prompt": "y"}
    if not is_card("mcp__ccd_session__start_session", card):
        bad += 1
        print("WRONG spawn: a proposal card held back")
    for tool, inp in [
        ("mcp__ccd_session__start_session", {"initiation": "user_asked"}),
        ("mcp__ccd_session__start_session", {"initiation": "own_initiative", "proposal_id": "t1"}),
        ("Agent", card),
    ]:
        if is_card(tool, inp):
            bad += 1
            print("WRONG spawn: a real start taken for a card:", tool, inp)
    if spawn_verdict("start a new session", SPAWN_MAX) is None:
        bad += 1
        print("WRONG spawn: a sixth start allowed without a fresh yes")
    # A transcript: a typed ask, two starts (one refused), then a mid-task
    # message from the user and one more start.
    import tempfile
    rows = [
        {"type": "user", "message": {"content": "Start a new session"}},
        {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "a", "name": "Agent"}]}},
        {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "b", "name": "Agent"}]}},
        {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "b", "is_error": True}]}},
    ]
    with tempfile.NamedTemporaryFile("w", suffix=".jsonl", delete=False, encoding="utf-8") as fh:
        fh.write("\n".join(json.dumps(r) for r in rows))
        path = fh.name
    if owner_and_spawns(path) != ("Start a new session", 1):
        bad += 1
        print("WRONG spawn count:", owner_and_spawns(path))
    rows.append({"type": "attachment", "attachment": {
        "type": "queued_command", "prompt": "then make a new session", "origin": {"kind": "human"}}})
    rows.append({"type": "attachment", "attachment": {
        "type": "queued_command", "prompt": "fork it", "origin": {"kind": "task-notification"}}})
    with open(path, "w", encoding="utf-8") as fh:
        fh.write("\n".join(json.dumps(r) for r in rows))
    if owner_and_spawns(path) != ("then make a new session", 0):
        bad += 1
        print("WRONG mid-task message:", owner_and_spawns(path))
    os.remove(path)
    # The real table: every ADR it names exists, every prefix is a path.
    adr_dir = os.path.join(ROOT, "docs", "adr")
    have = {int(f[:4]) for f in os.listdir(adr_dir) if f[:4].isdigit()}
    for prefix, nums in areas():
        if not nums <= have or not os.path.exists(os.path.join(ROOT, prefix)):
            bad += 1
            print("WRONG areas.md row:", prefix, sorted(nums - have))
    for cmd, bg, refused in [
        ('until grep -q "^EXIT" log.txt; do sleep 10; done; tail log.txt', False, True),
        ('until grep -q "^EXIT" log.txt; do sleep 10; done', True, False),
        ("while ! test -f x; do sleep 5; done", False, True),
        ("sleep 240; wc -l log.txt", False, True),
        ("sleep 2", False, False),
        ("cargo xtask emu-rec > log.txt 2>&1", False, False),
        ("grep -c until notes.md", False, False),
        ("python - <<'X'\nrow = 'until it does: wait sleep the core'\nX\necho ok", False, False),
        ("git commit -F - <<'EOF'\nwhile idle the core may sleep\nEOF", False, False),
        ("cat <<'X'\nnotes\nX\nuntil test -f y; do sleep 10; done", False, True),
        ('bash -c "until test -f y; do sleep 10; done"', False, True),
    ]:
        if (idle_verdict(cmd, bg) is not None) != refused:
            bad += 1
            print("WRONG idle verdict:", cmd, bg)
    for cmd, refused in [
        ("git worktree remove --force ../side", True),
        ("cd x && git -C /c/repo worktree remove ../side", True),
        ("git worktree list", False),
        ("git worktree add ../side HEAD", False),
        ("cargo xtask worktree-remove ../side", False),
    ]:
        if (worktree_verdict(cmd) is not None) != refused:
            bad += 1
            print("WRONG worktree verdict:", cmd)
    for cmd, refused in [
        ('git commit --no-verify -m "x"', True),
        ('git commit -n -m "x"', True),
        ("git -c core.hooksPath=/dev/null commit -m x", True),
        ("CLAUDECODE= git commit -m x", True),
        ("env -u CLAUDECODE git push origin x", True),
        ("$env:CLAUDECODE=''; git commit -m x", True),
        ("git push --no-verify origin x", True),
        ('git commit -q -m "the gate refuses --no-verify and core.hooksPath"', False),
        ("git commit -F - <<'E'\nno --no-verify\nE", False),
        ("git commit -am 'x'", False),
        ("git log -n 3", False),
        ("git log -n 3; git commit -q -F msg.txt", False),
    ]:
        if (around_verdict(cmd) is not None) != refused:
            bad += 1
            print("WRONG around verdict:", cmd)
    bad += scope_self_test()
    print("rules_gate self-test:", "ok" if not bad else f"{bad} wrong")
    return 1 if bad else 0


def scope_self_test():
    """Rule 6 on a made-up tree: each case a sheet's build list and the verdict."""
    import tempfile

    global REPO
    nl = chr(10)
    saved, bad = REPO, 0
    plan = nl.join(["| WM5 app | Keep | Modernize |", "|---|---|---|", "| Calculator | Basic | History; unit conversion |", ""])
    reg = nl.join(["## Registry", "", "| App | Sheet | Code |", "|---|---|---|", "| Calculator | docs/design/calc.md | apps/calc/ |", ""])
    head = nl.join(["| Item | From | Status | Code |", "|---|---|---|---|", ""])
    tape = "| Tape | apps-and-packs: History | built | apps/calc/src/lib.rs |"
    full = nl.join([tape, "| Units | apps-and-packs: Unit conversion | pending | |", ""])
    parity = nl.join(["", "## WM parity", "", "| WM feature or information | WM's | Status | Code |", "|---|---|---|---|", "| Memory keys | M+ M- MR MC | built | apps/calc/src/lib.rs |", ""])
    cases = [
        ("both rows, one pending, commit", full, False, True),
        ("both rows, one pending, strict", full, True, False),
        ("a planned item missing", tape + nl, False, False),
        ("built naming no file", full.replace("lib.rs", "nope.rs"), False, False),
        ("a bare later status", full.replace("| pending |", "| later |"), False, False),
        ("blocked without a blocker", full.replace("| pending |", "| blocked: soon |"), False, False),
        ("blocked by a hardware limit", full.replace("| pending |", "| blocked: hardware the X51v has no radio for rates |"), True, True),
        ("blocked by an arch line", full.replace("| pending |", "| blocked: arch 12 the network service is not decided yet |"), True, True),
        ("a Later heading", full + nl + "## Later" + nl + nl + "x" + nl, False, False),
        ("no WM parity table", full, False, False),
        ("a parity row built naming no file", full + parity.replace("lib.rs", "nope.rs"), False, False),
        ("a parity row pending, strict", full + parity.replace("| built | apps/calc/src/lib.rs |", "| pending | |"), True, False),
    ]
    for name, body, strict, want_ok in cases:
        with tempfile.TemporaryDirectory() as d:
            files = [
                ("docs/design/apps-and-packs.md", plan),
                ("docs/design/app-scope.md", reg),
                ("apps/calc/src/lib.rs", "//"),
                ("docs/design/calc.md", nl.join(["# Calc", "", "## Build list", "", head + body]) + (parity if "WM parity" not in body and name != "no WM parity table" else "")),
            ]
            for rel, text in files:
                os.makedirs(os.path.dirname(os.path.join(d, rel)), exist_ok=True)
                with open(os.path.join(d, rel), "w", encoding="utf-8") as fh:
                    fh.write(text)
            REPO = d
            verdict = scope_verdict({"apps/calc/src/lib.rs"}, strict)
            untouched = scope_verdict({"docs/other.md"}) is None
            if (verdict is None) != want_ok or not untouched:
                bad += 1
                print("WRONG scope case:", name, verdict)
            if name == "both rows, one pending, commit":
                stray = scope_verdict({"apps/wireless/src/lib.rs"})
                if stray is None or "registry" not in stray:
                    bad += 1
                    print("WRONG scope case: an unregistered app passed:", stray)
                if scope_verdict({"apps/api/src/radio.rs"}) is not None:
                    bad += 1
                    print("WRONG scope case: the app API is not an app")
                if scope_verdict({"shell/core/src/apps/mod.rs"}) is not None:
                    bad += 1
                    print("WRONG scope case: the organiser's store is not an app")
    REPO = saved
    return bad


def own_words():
    """`own_words.py`, beside this file (git runs this one apart from its folder)."""
    import importlib.util

    at = os.path.join(os.path.dirname(os.path.abspath(__file__)), "own_words.py")
    spec = importlib.util.spec_from_file_location("own_words", at)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def git_hook(mode):
    """Git's own commit-msg and pre-push hooks (tools/githooks): the same
    rules at the moment git acts, with the files really staged (a file
    changed by the same command as the commit reaches git, not the
    PreToolUse check). Claude's commands only (`CLAUDECODE` set): the
    commits and pushes pass. Exit 1 refuses."""
    if not os.environ.get("CLAUDECODE"):
        return 0
    if mode == "commit-msg":
        with open(sys.argv[2], encoding="utf-8") as fh:
            message = fh.read()
        staged = set(git("diff", "--cached", "--name-only"))
        reason = (
            commit_verdict(message, staged, areas(), shell=False)
            or driver_verdict(staged, message, staged=True)
            or own_words().commit_verdict(message)
        )
    else:
        head = git("rev-parse", "HEAD")[0]
        clean = not git("status", "--porcelain", "--untracked-files=no")
        # git hands the hook "<local ref> <local sha> <remote ref> <remote sha>" lines
        refs = [l.split() for l in sys.stdin.read().splitlines() if len(l.split()) >= 4]
        reason = push_verdict(head, clean, read_stamp(), [r[2] for r in refs])
        url = sys.argv[3] if len(sys.argv) > 3 else ""
        if not reason and own_words().is_public(url):
            for _, new, name, old in refs:
                # (a tag or branch taken away adds nothing; a new one is held
                # to the whole of what it holds)
                if name.startswith("refs/") and set(new) != {"0"}:
                    base = old if set(old) != {"0"} else "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
                    reason = reason or own_words().push_verdict(base, new)
    if reason:
        print("Refused by the owner's hard rules (tools/remind/rules_gate.py): " + reason, file=sys.stderr)
        return 1
    return 0


def main():
    if "--self-test" in sys.argv:
        return self_test()
    mode = sys.argv[1] if len(sys.argv) > 1 else "bash"
    if mode == "scope":
        global REPO
        REPO = repo_of(os.getcwd())
        reg = scope_registry()
        bad = []
        for app, sheet, _ in reg:
            bad += scope_problems(app, sheet, "--strict" in sys.argv)
        for b in bad:
            print("  " + b)
        print(f"scope: {len(reg)} apps, {len(bad)} problems" + (" (strict)" if "--strict" in sys.argv else ""))
        return 1 if bad else 0
    if mode in ("commit-msg", "pre-push"):
        try:
            return git_hook(mode)
        except Exception as e:  # a broken gate refuses, loudly
            print(f"rules_gate.py failed ({e}): fix the gate, don't bypass it", file=sys.stderr)
            return 1
    try:
        sys.stdout.reconfigure(encoding="utf-8")
        hook(mode)
    except Exception as e:  # a broken gate refuses, loudly
        deny(f"rules_gate.py failed ({e}): fix the gate, don't bypass it")
    return 0


if __name__ == "__main__":
    sys.exit(main())
