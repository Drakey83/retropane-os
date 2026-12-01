# Sync: LegacySync now, and modern sync in every app (R417)

A plan for the owner, 2026-11-24. His words after run today-0016: "we
should also probably start working on LegacySync if we are going to add
ways that the apps interact with the pc over the cradle, also we need to
add modern rule0 stuff to all of these apps such as ways to sync Google
Calendar and also way to sync modern task and note pc app".

Nothing here is built yet. Five choices at the end are his.

## Where things stand

| Piece | State |
|---|---|
| The dock link today | `cargo xtask net` on the PC answers `RPNET` lines over the cradle's USB serial port: weather, radar maps, address look-ups, photos, files to and from the PC, a PING keep-alive (R405). A developer's tool: no pairing, nothing encrypted, any program on the PC can talk to the device. Fine for weather; not for anyone's calendar, contacts or passwords. |
| Calendar | Reads an iCal link (built). CalDAV and Google: blocked on R247 (the project's Google registration, the owner's ruling). |
| Contacts | vCard 3/4 import and export, card and PC (built). CardDAV and Google: blocked on R247. |
| Tasks | CalDAV tasks and Google Tasks: blocked on R247. |
| Notes | No sync line in notes-rule0.md; export to text, Markdown, SVG, PNG only. |
| LegacySync (ADR-0028) | Research, the CAB and setup parsers, the `CeAppMgr.exe` stand-in and the link's design are done. The link waits on two lines of the roadmap: the device's random number generator (ADR-0029: the entropy is measured, the generator and its restart test are not built) and `rp-crypto` (X25519, ChaCha20-Poly1305, list signing, the Noise handshakes). |

## How others did it (rule 0)

- **Windows Mobile 5 + ActiveSync**: the PC did the syncing. Outlook on
  the PC was the only partner; the device's data went over the cradle in
  Microsoft's own protocol; a partnership was a pairing. Exchange
  (ActiveSync over the air) came later for businesses.
- **Android**: each account syncs from the phone itself over the network
  (a sync adapter per account: Google, CalDAV through DAVx5, Exchange).
  USB is only for files.
- **iOS**: the same, iCloud, Google or any CalDAV/CardDAV server from the
  phone; iTunes' cable sync is gone.
- **Lean Linux**: vdirsyncer keeps plain `.ics` and `.vcf` files in step
  with CalDAV/CardDAV servers; khal and khard read the files.

What the modern ones teach: **the device holds the account and talks to
the service itself**, so the same sync works on any connection and the PC
is not in the middle. What ActiveSync teaches: **a cable partner needs a
pairing**, or any program on the PC can read the device.

## Ours

1. **One sync engine on the device**, per app, speaking the services'
   own standards (iCalendar, vCard, CalDAV, CardDAV, Google's APIs). It
   doesn't care how its bytes travel. The local copy always opens at once;
   changes made offline queue with a "not yet synced" mark (already the
   calendar sheet's rule).
2. **Two ways for the bytes, the same engine**: through the PC on the
   cradle now, and on the X51v's own Wi-Fi when that driver lands (R413).
   Moving to Wi-Fi then changes nothing in the apps.
3. **The cradle link secured first.** Before any account's data crosses
   the cable, LegacySync's link replaces the open serial port: paired once
   with a 6-digit code on both screens, every frame encrypted and checked
   (ADR-0028's design). The relay's jobs move into LegacySync, a real
   Windows program, instead of a developer's `cargo xtask`.
4. **The PC carries, it doesn't keep.** The relay passes the device's
   requests on; account tokens live on the device (in its encrypted store)
   and go to Google or the CalDAV server only. This is also what keeps
   Google's review free (R247's correction: data goes between the user's
   own device or PC and Google, never through a server of ours).
5. **Outlook on the PC (the ActiveSync user's case)** is the one place the
   PC must do the syncing, since Outlook's own data lives there: a later
   LegacySync part, through Outlook's own programming interface.

Why this beats both: ActiveSync tied everything to one PC program and
one cable; the phones need their own internet. Ours works on the cable
today with the PC's internet, works on Wi-Fi later with no change, and
never hands an account to the PC or to us.

## Notes: what to sync with

| Choice | What it is | Good | Against |
|---|---|---|---|
| **A. A folder of Markdown files** (recommended) | Each note a `.md` file in a folder on the PC (an Obsidian vault, a OneDrive or Dropbox folder, any folder); ink beside it as an SVG | No account, no registration; Obsidian, VS Code, Joplin, Typora and every phone's Markdown app read it; the cloud folder carries it to the phone; plain files outlive any service | A folder chosen once on the PC |
| B. Microsoft OneNote | Through Microsoft Graph | Many people use it | Needs the project registered with Microsoft (like R247); pages are HTML, ink is OneNote's own format |
| C. Google Keep | | Popular | **No public way in**: Keep's API is for company (Workspace) accounts only; personal accounts can't be reached |
| D. Nextcloud Notes | Its API, or the same Markdown folder over WebDAV | Self-hosted, open | Few people run Nextcloud; D's WebDAV road is A's files anyway |

A works with B's and D's people too, through their apps' folder import,
so A first.

## The order (each step its own kit or test image)

1. **`rp-crypto` and the Noise handshakes** (no random numbers needed:
   the roadmap's own note). X25519, ChaCha20-Poly1305, BLAKE2s, Ed25519
   signing, each with the published test vectors; the frame codec. Can
   start now.
2. **The device's random number generator** (ADR-0029's last steps: the
   restart test's healthy rows, the generator). Gates every key the device
   makes.
3. **LegacySync's link, version 1**: the Windows program with its own
   WinUSB interface (ADR-0028; the serial port's speed is the owner's
   "very slow" complaint, R413, and is measured before and after),
   pairing by code, and today's relay jobs (weather, maps, photos, files,
   From PC) inside the encrypted link. The open serial relay stays for
   developer test images only.
4. **Calendar**: iCal link (built) over the new link; then Google
   Calendar (after R247's ruling), then CalDAV (iCloud, Fastmail,
   Nextcloud) with an app password.
5. **Contacts**: Google Contacts and CardDAV, the same engine and
   Connections page; duplicates offered as one merge (the sheet's rule).
6. **Tasks**: Google Tasks and CalDAV tasks; Microsoft To Do with the
   Outlook step if the owner wants it (registration again).
7. **Notes**: the Markdown folder (A), two-way, last change wins per
   note with the other kept as a copy, never lost.
8. **Outlook on the PC** (calendar, contacts, tasks), LegacySync's own
   part.
9. **Wi-Fi** (R413): the same engines over the air.

## What the owner decides

1. **The order**: the secured link first (steps 1 to 3, then the apps),
   as recommended; or the apps' sync first over today's open serial
   relay, accepting that anyone's account crosses an unencrypted cable.
2. **R247**: who registers RetroPane with Google, and when (blocks steps
   4 to 6's Google parts; CalDAV and CardDAV don't wait for it).
3. **Notes**: A (a Markdown folder), B, or D.
4. **Microsoft**: register with Microsoft too (OneNote, To Do,
   Outlook.com), or leave Microsoft to Outlook on the PC (step 8).
5. **R413**: Wi-Fi moved up (a roadmap ruling, still open).

**Decided 2026-11-30 (Claude's call under the owner's delegation of that
day: "I will let you make the small decisions, the only thing I want input
on are the look and design of thing and the ports"):**

1. **The order:** the secured link first. Rule 0: ActiveSync carried
   accounts over the cable in clear and the textbook "make it work, secure
   it later" ships the hole; ours puts TLS on the device before any account
   crosses a cable, so moving to Wi-Fi later changes nothing.
2. **R247:** stays with the owner. It is not a design question, but only he
   can register a project with Google (his account and its terms).
   CalDAV/CardDAV go ahead without it.
3. **Notes:** A, the Markdown folder. It needs no account or registration,
   every editor reads it, and plain files outlive any service. B is
   OneNote's lock-in and needs a registration; D is A over WebDAV.
4. **Microsoft:** left to Outlook on the PC (step 8) for now. Registering
   with Microsoft would be a second R247 for the owner; revisit when R247
   is done.
5. **R413, Wi-Fi moved up:** yes. Phase 6's offline work (the ACX100
   driver's RE from Windows Mobile's driver with REA, the firmware from the
   ROM dump, the network stack and TLS on the host) starts right after the
   current loose ends and apps kit, ahead of the remaining Phase 7 lines;
   its device steps go into normal kit runs.
