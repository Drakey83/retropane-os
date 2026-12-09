# Windows Mobile compatibility: every app keeps all its WM counterpart's data

The owner, 2026-12-04: "for backwards compatibility, which we need to start
working on building in, we need to make sure all of the apps that we are
building now work with and are compatible with all of the information that
would work with there WM counterparts, especially through ActiveSync... and
eventually LegacySync once we build it out."

He repeated it on 2026-12-05, to be documented and started while the
happy path is worked on. Claude's order (the owner's delegation
2026-11-30): the happy-path kit first, then O10's W1 (the store's missing
fields with their round-trip tests), app by app in the table's order.

So this is a standing rule for every app, built now and later:

1. **Nothing a WM5 app could hold is lost here.** Every field its Windows
   Mobile counterpart kept (and that ActiveSync carried to Outlook) has a
   place in our store, even when our screens don't show it yet. A record
   that comes in from a WM device, from Outlook through ActiveSync, or from
   a `.vcf` / `.ics` file goes out again with every field it came in with.
2. **Our extra fields never break the old side.** What we add (colours,
   pinned notes, map pins, ring styles, time zones by name) is either mapped
   onto a WM field that means the same, or kept beside it, so a WM partner
   sees an ordinary record.
3. **Each app's Rule 0 sheet gets a "WM data" line**: its counterpart's
   fields (the table below), what we keep, what we map, and the test that
   proves a round trip.

What the apps' screens look like is not this page's subject; only what
they keep and exchange.

## How the data travels (three ways, one model)

| Way | What it is | State |
|---|---|---|
| **Files** | vCard 3/4, iCalendar (events and to-dos), text/Markdown notes, on the card or over the dock | vCard and iCal events both ways in the apps; iCal to-dos both ways in Tasks' menu (R506, 2026-12-09; `rp_pim::todo`); every line a file brings is kept (W1, 2026-12-05) |
| **ActiveSync / WMDC** | A PC (Windows XP's ActiveSync 4.5, Vista/7's Windows Mobile Device Center, and WMDC where it still runs on Windows 10/11) sees the X51v as a Windows Mobile device and syncs Outlook's contacts, calendar, tasks, notes and mail with it | Not started. See "The ActiveSync way" below |
| **LegacySync** | Our Windows program doing ActiveSync's jobs on today's Windows over our own secure link (ADR-0028) | Research and the CAB/setup parsers are done; the link waits on the random number generator (ADR-0029) and `rp-crypto` |

All three read and write **the same records** (pim-store.md). So whatever
field one way carries, the store must already hold.

## Rule 0: how others kept their data compatible

- **Windows Mobile 5:** POOM (Pocket Outlook Object Model) records in
  `pim.vol`. ActiveSync matched them with Outlook item for item. A field
  Outlook had and the device didn't (for example most of a contact's
  extra fields on older devices) was kept on the PC and never shown.
- **Palm OS:** HotSync conduits per app. Fields the handheld lacked were
  dropped on the next sync (a known data-loss complaint).
- **Android and iOS:** each account's sync adapter keeps the server's
  record whole (Android's `SYNC1`-`SYNC4` columns and `data` rows of any
  MIME type; iOS keeps unknown vCard and iCal properties). Nothing unknown
  is dropped.
- **Ours:** the store's records are tagged fields, and an unknown tag is
  skipped, not lost (pim-store.md "The format"). That is Android's lesson
  with a 2005 device's cost: a WM field we don't show yet is one more tag,
  carried through every edit. **Why ours wins:** Palm lost data, WM leaned
  on the PC keeping it, and Android needs a database engine; ours keeps
  everything on the device in the store it already has, and one model
  serves files, ActiveSync and LegacySync.

## The apps, their WM counterparts, and the gaps

Sources: Microsoft's POOM documentation (`IAppointment`, `IContact`,
`ITask`, and the property IDs `PIMPR_*`) and Exchange ActiveSync's open
specifications (`[MS-ASCAL]`, `[MS-ASCNTC]`, `[MS-ASTASK]`, `[MS-ASNOTE]`,
`[MS-ASEMAIL]`). Each one is **likely** (public documentation) until
it is checked against a real WM5 device's records and WMDC on the owner's
PC (docs/CLEANROOM.md; the verify-yourself rule).

| App | WM5 counterpart's data | Ours today (store tags) | Missing |
|---|---|---|---|
| **Calendar** | Subject, location, start, end/duration, all day, reminder (set, minutes, sound, vibrate, repeat), recurrence (daily/weekly/monthly/yearly, interval, days, Nth weekday, end by date or count) and its exceptions, busy status (free/tentative/busy/out of office), sensitivity (private), categories, notes, attendees and meeting status, time zone | Title, place, note, start, minutes, all day, remind / remind at, ring and tone, calendar, repeat, zone, source, hidden | Busy status, sensitivity, categories, attendees and meeting status, recurrence exceptions (moved or deleted instances), the reminder's sound file |
| **Contacts** | Name parts (title, first, middle, last, suffix), nickname, company, department, job title, office, three e-mails, about 15 phone kinds (mobile, home, home 2, work, work 2, fax both, pager, car, radio, assistant, company main), three addresses (work, home, other) each in parts, web page, IM address, birthday, anniversary, spouse, children, assistant's name, manager, categories, notes, picture, ringtone, customer and account IDs | First, last, company, job, mobile, home, work, e-mail, address, the extra phones and e-mails with labels (`MORE`), website, birthday, anniversary, favourite, picture, map pin | Title, middle, suffix, nickname, department, office; the phone kinds beyond labels (they map through `MORE`'s labels: needs a fixed label list); addresses in parts and three of them; IM; spouse, children, assistant, manager; categories; ringtone; account and customer IDs |
| **Tasks** | Subject, priority (high/normal/low), status, start, due, complete and date completed, reminder, recurrence (regenerating or fixed), sensitivity, categories, notes | Title, due, priority, done, the done log, list, parent (subtasks), remind at, ring and tone, note | Start date, date completed, sensitivity, categories, regenerating recurrence (after done, not on a fixed day) |
| **Notes** | `.pwi` files: typed text and ink with pen widths and colours, a voice recording inside, a folder | Text, pages, ink, paper, colour, pinned, changed | A recording inside a note, folders as WM had them (ours are lists), the `.pwi` file itself (import only, as text and ink) |
| **Inbox** (not built) | ActiveSync mail, SMS, MMS; folders; attachments | — | All. The Inbox sheet starts from this row |
| **Pocket Internet Explorer** (not built) | Favorites (synced with the PC's IE), history | — | All. The browser's sheet starts from this row |
| **Files** (not built) | ActiveSync's synced "My Documents" folder; Pocket Word `.psw`, Pocket Excel `.pxl` (converted by ActiveSync 3.x) | — | The File Explorer's sheet decides which old formats it opens |
| **Media** (not built) | Windows Media Player's synced playlists | — | The Media sheet |

**Categories** come up in three apps: WM kept one free-text category list
shared by Calendar, Contacts and Tasks. Ours has calendars (Calendar) and
lists (Tasks). One store-wide `CATEGORIES` tag (a list of names), which our
calendars and lists map onto, closes it for all three at once.

## The ActiveSync way (what "through ActiveSync" needs)

ADR-0028's vote L1 picked **B**: LegacySync on today's Windows, talking our
own secure protocol, because old **PC-side** software needs only
ActiveSync's PC-side interfaces. The owner's direction of 2026-12-04 adds
the other half: a PC that still runs **real ActiveSync or WMDC** should
sync with RetroPane like it did with Windows Mobile.

What that takes on the device (all **likely**, to check on the owner's PC,
which has WMDC 6.1 installed: activesync-interfaces.md):

1. **The USB function ActiveSync expects:** RNDIS (a network over USB),
   then the device announcing itself the way WM5 did.
2. **The connection's services:** RAPI (files, registry, starting
   programs) and the sync service.
3. **The sync itself:** ActiveSync 4.x syncs Outlook with a WM5 device
   using the Exchange ActiveSync protocol (WBXML commands such as `Sync`
   and `FolderSync`), which Microsoft documents openly (`[MS-ASCMD]` and
   the class specs above). One implementation of it serves this and,
   later, Exchange / Outlook.com accounts over the air.

**Claude's call (the owner's delegation 2026-11-30), with its reason:**
the order is (1) the data model first, now: every app's missing fields
above go into the store, carried even before a screen shows them, so
nothing synced later can be lost; (2) LegacySync's link as ADR-0028
plans; (3) the ActiveSync wire (RNDIS, RAPI, EAS) after it, sharing the
device's sync engine. Reason: the data model is what every way depends on
and costs a few tags per app; the wires need the random number generator,
`rp-crypto` and the USB networking function first. ADR-0028 is not
re-voted: L1's B stands for the PC-side interfaces; this page records the
owner's direction adding real ActiveSync's sync as a second way.

## Security

Real ActiveSync's link has no encryption and trusts whatever is on the
cable (ADR-0028's table). So the ActiveSync way is **off until the user
turns it on**, asks on the device before a new PC's first sync ("Sync with
this PC?"), and never carries passwords or the device's keys. LegacySync's
paired, encrypted link stays the default (docs/security.md).

## What would overturn it

- A WM5 field that turns out to hold something our store can't carry as a
  tag (for example a binary blob larger than a record allows): then that
  field gets its own file beside the store.
- WMDC refusing any device but Microsoft's own on Windows 11 even with
  RNDIS right: then the ActiveSync way is for XP/Vista/7 PCs only, and
  LegacySync covers Windows 11.

## As built (2026-12-05, W1, W2's data and W4)

The owner, 2026-12-05: "you document things and then never address them
again, i want you to look into it now". Built the same day:

- **Rule 0 for the gaps.** Windows Mobile left a field it couldn't hold
  to the PC's copy, Palm dropped it, iOS keeps unknown vCard and iCal
  properties. Ours: the fields a WM screen showed get fields of ours
  (contacts' title, middle, suffix, nickname, department, address kind;
  tasks' start day; categories and the UID on all three), and **every
  other line comes in and goes out whole** in one `KEEP` field per record
  (`rp_pim::keep`, 768 bytes, store tag 42), checked on the way out so a
  damaged store can never break the file it is written into. Why ours
  wins: no table of WM fields to keep in step, nothing lost through any
  number of edits, one field per record.
- **Tags** (pim-store.md, version 4): 41 `CATEGORIES`, 42 `KEEP`, 43
  `UID`, 44 `ADDRESS_KIND`, 26 `START_DAY`, 55-59 contacts' name parts,
  nickname and department. A record holds 32 fields (it was 16; a full
  WM contact is 25).
- **Per app:** each sheet's "WM data" section (W4) says what is kept as a
  field, what is kept whole, the round-trip test and what is not done.
- **Contacts' form** keeps what it doesn't show when it saves.
- **Tasks:** `rp_pim::todo` reads and writes iCal to-dos with every WM
  Tasks field; the app's Import and Export are R506.
- **A repeat's days left out** (2026-12-06, R550): a file's `EXDATE`
  values are read as the appointment's own wall days (a UTC one or one in
  another zone moved into the start's first) and kept two bytes a day in
  their own field (`tag::LEFT_OUT`, 45; `rp_pim::left_out`); the views,
  Today's agenda and the reminders skip them, and the file gets them back
  as one `EXDATE` line of the start's kind.
- **Still open:** Notes' `.pwi` (W3), the screens for the new fields, a
  moved instance (`RECURRENCE-ID`, kept whole) shown in its place,
  deleting one day of a repeat on the device (R566, a look question), the
  wire (W5), and checking the `X-MS-` names against a real Outlook export
  (R508).

## Steps (ROADMAP, the "WM compatibility" line)

- [x] W1. The store's missing fields, app by app (the table), each with a
  round-trip test: the record in through vCard/iCal with every field, out
  again equal. Contacts, Calendar and Tasks 2026-12-05 ("As built");
  Notes' fields come with W3's `.pwi` reader.
- [ ] W2. `CATEGORIES` across Calendar, Contacts and Tasks: the data
  (one store tag, read and written by all three) built 2026-12-05; the
  screens that show and set them, and calendars and lists mapped onto
  them, are left.
- [ ] W3. Read a WM5 `pim.vol` and `.pwi` notes copied off a WM device
  (import, on the PC side first): the owner's X50v, if it still runs WM, is a source.
- [x] W4. Each app's Rule 0 sheet gets its "WM data" line (Contacts,
  Calendar, Tasks 2026-12-05; Notes with W3).
- [ ] W5. The ActiveSync wire (RNDIS, RAPI, EAS sync), after LegacySync's
  link.
