"""Nobody's own sentences on the public page.

Two checks, both run by `rules_gate.py` from git's own hooks:

- at a commit: an added line that credits a quotation to a person (a chatty
  sentence in quotation marks beside "the owner", "the user", "he", "asked")
  is refused. A decision is written as a plain statement.
- at a push to a public remote: every line the push adds, and its messages,
  is held against what was typed to Claude on this PC (the sessions' own
  files, read here and never copied into the repo): a run of 6 words of one
  message inside quotation marks, or of 10 anywhere in prose, is refused.

The usual guard is a list of banned words in the repo, which would publish
the very thing it guards; this one keeps no words in any tracked file.

    python -I tools/remind/own_words.py tree     # the whole working tree
"""

import glob
import json
import os
import re
import subprocess
import sys

CREDIT = re.compile(r"\b(owner|user|he|his|him|asked|said|says|wants|wanted|told|request)\b", re.I)
CHAT = re.compile(
    r"\b(i|im|i'm|ive|i've|dont|don't|doesnt|cant|wont|isnt|didnt|lets|let's|we|my|me|alot|really|should|want|why)\b",
    re.I,
)
CODE = re.compile(r"[{}=\\<>`|]|::")
QUOTE = re.compile(r'["“]([^"“”]{12,400})["”]')
MARK = re.compile(r"^\s*(//[/!]?|#|\*|>)\s?")
PROSE = (".md", ".html", ".txt")
TEXT = PROSE + (".rs", ".toml", ".py", ".ps1", ".sh", ".c", ".h", ".js", ".css", ".yml", ".S", ".ld")
IN_QUOTES, ANYWHERE = 6, 10
CACHE = os.path.join(os.path.expanduser("~"), ".claude", "retropane-own-words.json")


def prose(path, lines):
    """The lines a person reads, as one text: all of a page, a program's comments."""
    if path.endswith(PROSE):
        return " ".join(l.strip() for l in lines)
    return " ".join(MARK.sub("", l).strip() if MARK.match(l) else (l.split("//", 1)[1] if "//" in l else "\0") for l in lines)


def credited(path, lines):
    """Quotations credited to a person in `lines`."""
    text = re.sub(r"\s+", " ", prose(path, lines))
    for m in QUOTE.finditer(text):
        q = m[1]
        if "\0" in q or len(re.findall(r"[a-z']+", q)) < 4 or CODE.search(q) or not CHAT.search(q):
            continue
        if CREDIT.search(text[max(0, m.start() - 60) : m.start()]):
            yield q


def words(text):
    return re.findall(r"[a-z0-9]+", text.lower().replace("'", "").replace("’", ""))


def typed(line):
    """What one line of a session's file says was typed, if anything."""
    if '"queued_command"' not in line and '"type":"user"' not in line:
        return []
    try:
        o = json.loads(line)
    except ValueError:
        return []
    a = o.get("attachment") if o.get("type") == "attachment" else None
    if isinstance(a, dict) and a.get("type") == "queued_command":
        p = a.get("prompt")
        return [p] if (a.get("origin") or {}).get("kind") == "human" and isinstance(p, str) else []
    if o.get("type") != "user" or o.get("isMeta") or o.get("isCompactSummary"):
        return []
    c = (o.get("message") or {}).get("content")
    c = [c] if isinstance(c, str) else [x.get("text", "") for x in c or [] if isinstance(x, dict) and x.get("type") == "text"]
    return [t for t in c if t.strip() and not t.lstrip().startswith("<")]


def messages():
    """Everything typed on this PC; a file is read once for each size it has had."""
    try:
        with open(CACHE, encoding="utf-8") as fh:
            kept = json.load(fh)
    except (OSError, ValueError):
        kept = {"files": {}, "said": []}
    said, changed = set(kept["said"]), False
    base = os.path.join(os.path.expanduser("~"), ".claude", "projects")
    for p in glob.glob(os.path.join(base, "*retropane*", "*.jsonl")):
        size, at = os.path.getsize(p), kept["files"].get(p, 0)
        if size == at:
            continue
        changed = True
        with open(p, encoding="utf-8", errors="replace") as fh:
            fh.seek(at if at < size else 0)
            for line in fh:
                said.update(typed(line))
        kept["files"][p] = size
    if changed:
        kept["said"] = sorted(said)
        with open(CACHE, "w", encoding="utf-8") as fh:
            json.dump(kept, fh)
    return said


def runs(said):
    """Every run of six words of a message short enough to be talk, not a paste."""
    out = set()
    for m in said:
        if len(m) >= 900 or re.search(r"`|\*\*|docs/|\.md\b|^(Go|Ready|Run|Accept)\b.*:", m):
            continue
        w = words(m)
        out.update(tuple(w[k : k + IN_QUOTES]) for k in range(len(w) - IN_QUOTES + 1))
    return out


def own(path, lines, known):
    """Runs of a typed message in `lines`."""
    text = re.sub(r"https?://\S+|\s+", " ", prose(path, lines))
    for part, least in [(q[1], IN_QUOTES) for q in QUOTE.finditer(text)] + [(text, ANYWHERE)]:
        w, k = words(part), 0
        while k + IN_QUOTES <= len(w):
            j = k
            while j + IN_QUOTES <= len(w) and tuple(w[j : j + IN_QUOTES]) in known:
                j += 1
            n = j - k + IN_QUOTES - 1 if j > k else 0
            if n >= least:
                yield " ".join(w[k : k + n])
            k = max(j, k + 1)


def added(*args):
    """The added lines of a diff, by file, each run of lines on its own."""
    out = subprocess.run(["git", "diff", "-U0", "--no-color", *args], capture_output=True).stdout
    path, block = "", []
    for l in out.decode("utf-8", "replace").split("\n"):
        if l.startswith(("+++ ", "@@")):
            if block:
                yield path, block
            block = []
            path = l[6:].strip() if l.startswith("+++ ") else path
        elif l.startswith("+"):
            block.append(l[1:])
    if block:
        yield path, block


def commit_verdict(message):
    """None, or why the staged lines or the message can't be committed."""
    found = [(p, q) for p, b in added("--cached") if p.endswith(TEXT) for q in credited(p, b)]
    found += [("the message", q) for q in credited("m.md", message.split("\n"))]
    if found:
        p, q = found[0]
        return f'a person\'s own sentence is quoted ({len(found)} such): {p}: "{q[:60]}". Write the decision as a plain statement'
    return None


def push_verdict(base, head):
    """None, or why `base..head` can't go to a public page."""
    known = runs(messages())
    line = subprocess.run(["git", "merge-base", "--is-ancestor", base, head], capture_output=True).returncode == 0
    steps = subprocess.run(["git", "rev-list", f"{base}..{head}"], capture_output=True, encoding="utf-8").stdout.split()
    # (each commit's own lines, so what one adds and the next takes away is
    # seen too; a history written anew is held to what its end adds)
    parts = [x for c in steps for x in added(c + "^", c)] if line else list(added(base, head))
    found = [(p, q) for p, b in parts if p.endswith(TEXT) for q in [*credited(p, b), *own(p, b, known)]]
    log = subprocess.run(["git", "log", "--format=%B", f"{base}..{head}"], capture_output=True).stdout.decode("utf-8", "replace")
    found += [("a commit's message", q) for q in [*credited("m.md", log.split("\n")), *own("m.md", log.split("\n"), known)]]
    if found:
        p, q = found[0]
        return f'{len(found)} of a person\'s own sentences would go public, the first in {p}: "{q[:60]}"'
    return None


def is_public(url):
    """Whether a remote is a page anybody can read."""
    return "github.com" in url and not re.sub(r"(\.git)?/?$", "", url).endswith("-private")


def self_test():
    bad = 0
    for text, want in [
        ('/// R1 (the owner, 2026-01-02: "i dont want this thing to blink"): steady', 1),
        ("/// R1 (2026-01-02): steady, never blinking", 0),
        ('/// The user sees "Cannot open the card" and a key', 0),
        ('    say("the owner said we should not");', 0),
    ]:
        if len(list(credited("a.rs", [text]))) != want:
            bad += 1
            print("WRONG own words:", text)
    known = runs({"please make the blue one a lot bigger than the red one today"})
    for text, want in [
        ('> "make the blue one a lot bigger"', 1),
        ("make the blue one a lot bigger", 0),
        ("please make the blue one a lot bigger than the red one", 1),
    ]:
        if len(list(own("a.md", [text], known))) != want:
            bad += 1
            print("WRONG typed words:", text)
    for url, want in [
        ("https://github.com/a/retropane-os", True),
        ("https://github.com/a/retropane-os-private.git", False),
        ("C:/backup/retropane-os", False),
    ]:
        if is_public(url) != want:
            bad += 1
            print("WRONG public page:", url)
    return bad


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    if "--self-test" in sys.argv:
        return 1 if self_test() else 0
    known = runs(messages())
    files = subprocess.run(["git", "ls-files"], capture_output=True, encoding="utf-8").stdout.split("\n")
    n = 0
    for p in files:
        if p.endswith(TEXT) and os.path.isfile(p):
            with open(p, encoding="utf-8", errors="replace") as fh:
                lines = fh.read().split("\n")
            for q in {*credited(p, lines), *own(p, lines, known)}:
                n += 1
                print(f"{p}: {q[:160]}")
    print(f"own words: {n} found")
    return 1 if n else 0


if __name__ == "__main__":
    sys.exit(main())
