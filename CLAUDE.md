# Working on RetroPane OS (read at the start of every session)

0. **The number one rule: iterate, don't imitate; be clever, modern and
   efficient.** Before designing or building anything (a driver, a filter, a
   test, a table of values), write down in the plan or the commit: what Dell,
   Windows Mobile, Linux or the textbook does (a finding, never the answer); the
   best way today's tools allow (computed offline, measured, fitted to this
   exact hardware); and why ours beats the original. A textbook default or a
   copied value is a first draft to beat, not a design. The user should never
   have to ask for this again (2026-10-25: the scaler filter started as a 1980s
   cubic until the user asked). **Enforced, not only printed:**
   `tools/remind/rules_gate.py` (PreToolUse hooks in `.claude/settings.json`)
   refuses: a commit holding code without an `Iterate:` line (60+ characters:
   vendor or textbook way; ours; why it wins; docs-only commits may say
   `Iterate: n/a`); a commit naming a co-author or generator; a commit touching
   an ADR-decided area (`docs/adr-areas.md`) without naming one of its ADRs; a
   `git push` unless `cargo xtask ci` passed on exactly that commit
   (`target/ci-pass.txt`); another session or agent unless the latest message
   asks for one (a message the user sends mid-task counts; at most 5 per go,
   then a fresh yes); a wait on a run in the foreground (a sleep loop or a long
   sleep: waits go in the background while the work goes on, 2026-12-07); git's
   plain worktree removal (`cargo xtask worktree-remove`, R591). Git's own hooks
   (`tools/githooks`, `core.hooksPath`) run the commit and push checks again as
   git acts, on Claude's commands only (`CLAUDECODE` set), so a file changed in
   the same command can't slip past. The printed reminders (`remind.py`) only
   show the rules.
   **Proof, not words (2026-12-25):** every driver has a record in
   [docs/drivers/](docs/drivers/README.md), Dell's figure and ours from the same
   test on the X51v; its state is worked out from the two, never typed. A commit
   changing a driver names its record (`Record: <part>.<measure>`), `cargo xtask
   drivers` (in CI) refuses a claimed win with no X51v run, a driver with no
   record, a new copied value with no verdict and a figure that got worse. The
   gate can still be passed by a bad test or an untrue line (README, "What the
   guard cannot catch"): never say that breaking this rule is impossible.
1. **Read [docs/ROADMAP.md](docs/ROADMAP.md) "Now: the gate" before choosing any
   work or answering a progress question.** The gate holds the architectural lines
   (`arch N` in the ledgers of
   [docs/research/2700g-full-potential.md](docs/research/2700g-full-potential.md)
   and [docs/research/cpu-full-potential.md](docs/research/cpu-full-potential.md))
   phase by phase: work waits only when its design depends on an open
   architectural line, and you name that line ("the gate" alone is not a reason).
   Optimizations are worked from
   [docs/research/backlog.md](docs/research/backlog.md), top first. Report the
   count from `cargo xtask gate` (never from memory) in every summary, change a
   ledger row only with the run (or the ruling) that shows it, and add no
   architectural line without approval.
2. Before answering "have we done X?", look in the docs that plan X (the
   roadmap, the two full-potential pages, `docs/quality-audit.md`, the
   ADRs) instead of answering from memory. Before writing any report's
   push, merge or CI claim, follow [docs/reports/README.md](docs/reports/README.md)
   (a push or merge after a report is written gets its own dated merge
   record in that report, in the same session).
3. A plan written down is a plan to follow: when a session's work is
   decided, the roadmap's step list is where it goes, and where the next
   session picks it up.
4. **Nothing parked is lost:** anything set aside, whether the user raised
   it or you found it, goes on [docs/reminders.md](docs/reminders.md) in the
   same reply, with a trigger (`device-run`, `image:rp-<name>`,
   `after:<what>`, `date:`, `session`). The hooks print the open ones at
   session start and before every device run or test-image build: fold the
   due ones into that run, or say why not. Every summary names the reminders
   that came due; a row closes only with its commit or run (`done <ref>`),
   or the reason (`dropped <reason>`).
5. **One session; Claude decides the small things** (2026-11-30). Work
   in the one session the user is in; put up no fresh-session or
   side-session cards. Decide every technical, test, tooling, order and
   stale-row question yourself and record it as "Claude's call" with its
   reason (that counts as the reason in rule 4). Ask the user only about
   how things look (visual design, mock-ups) and the game ports, in one
   sheet; never end a turn asking whether to keep going. A device run still
   waits for the user's "ready". **Since 2026-12-17 each piece of work gets
   a fresh session, one at a time**: a
   session works only the line the user gives it (or the top open line of
   ROADMAP "Now: kit os-0041, then one session at a time"), keeps to the
   work order, and before it ends writes where that line stands back into
   that section. Claude still starts no session of its own.
6. **This repository is public: nothing personal goes in it.** Record a
   decision as a plain statement with its date ("Decision 2026-12-26: the
   volume card is C"). Never write who said it, anyone's words, mood,
   family, sleep, whereabouts, town, home, network, PC, names or usernames
   into a tracked file, a test (its name or its data), a commit message or
   a pull request. The words themselves go only in the private notes
   outside the repository. Commits carry GitHub's no-reply address.
