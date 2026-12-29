# R247: Google sign-in and Calendar, for any user (sheet for 2026-12-25)

Decided 2026-11-15: anyone may sign in to their own Google account and have their information kept the same, with no OAuth setup of
their own. Also: Google and the user's own device or PC only, never a server of the project's. **Nothing is registered and no account
is made: that is the yes, and the to do.** Facts read on Google's own pages on 2026-12-25; what no page says is marked so.

## The ruling, 2026-12-25 (it settles the pick)

Google in RetroPane OS is free, for more than calendars, and for more than
100 people, as other open systems have it. So:

1. **Free, all of it.** No fee is accepted anywhere. If a step turns out to
   cost money, find the free way or bring it to the user; never plan on
   paying.
2. **Not only Calendar:** Calendar, Contacts, Tasks, then Drive and Gmail.
3. **Everyone, not 100 people.** Google's review is part of the job, done
   before release. The 100 is only the count until the review passes.

What was checked the same day:

- **Linux does it.** GNOME Online Accounts signs in to Google for mail,
  calendar, contacts and files with one client for the project, its id in
  the source (its README). How GNOME passed Google's review was not found.
- **More than 100:** Google's page limits an app "to 100 new users until it
  is verified". After that, no limit is stated.
- **The paid yearly assessment** is only for "restricted" permissions
  (Gmail), and Google's developer page asks it of apps that can reach the
  data. Ours never does (the ruling of 2026-11-15). Google's help page is
  worded more broadly, and its review team decides, so Gmail goes last, in
  a review of its own: Calendar, Contacts and Tasks can't be held up by it.
- **The web address** is the one place money could come in. Google wants
  the home page on an address the project owns. Free ways, in order: the
  project's github.io page (Google has lately refused some: a report of
  2026-12-11 has no fix yet), then a free eu.org name (given to people and
  non-profits since 1996; not tried with Google). Neither is proven.

A, B and C below are kept as the record; the ruling replaces them.

## What a user does (the design)

1. On the X51v or in LegacySync: **Sign in with Google**. LegacySync opens
   the PC's own browser at Google's page. The password is typed to Google,
   never to us.
2. They press Allow. The PC hands the X51v its own key, once, sealed.
3. From then on the X51v talks to Google itself over Wi-Fi, away from the
   PC. LegacySync is needed for the sign-in only.

Why the PC and not a code typed on a phone: Google's sign-in for devices
without a browser allows only a short list of permissions (name and email,
Drive files, YouTube), and **Calendar is not on it**. So the browser must
be a real one, and LegacySync is already on the user's PC.

Rule 0. Windows Mobile synced through Outlook on a PC, every time. DAVx5
and Thunderbird sign in on the device's own browser, which we don't have.
Ours needs the PC once and then never again, with no server between and
only the changed events fetched (Google's sync tokens), so a sync costs
the radio seconds.

## What registering with Google means for the user

| | |
|---|---|
| **What it is** | A free Google Cloud project named RetroPane, holding one "Desktop app" sign-in client that ships inside LegacySync. One for everybody; no user ever makes one |
| **Cost** | Calendar's standard tier: Google says its use. The review: no fee is stated on any page read. A web address: the free ways first (above). The paid yearly assessment is for Gmail-type permissions through a server, not this |
| **What users see** | On Google's permission page: the app's name, logo, support email, and links to its home page and privacy policy. **The support email is public**, so it should be one made for the project, not the own |
| **What Google alone sees** | The Google account as the project's owner, and a contact email for notices |
| **What the user must do themselves** | Pick the account and email; accept Google's terms; own a domain and prove it to Google; press Submit; answer the reviewer's emails |
| **What Claude makes** | The home page and privacy policy text, the logo at 120 x 120, the reasons for the permission, the script for the video Google asks for (the whole sign-in shown), all the code |
| **How long** | Google's page says 3 to 5 business days for this kind of permission; another of its pages warns it can take longer |

**Before the review is passed** it already works, with two catches: users
see Google's "unverified app" warning first, and only **100 people ever**
can sign in (a lifetime count that can't be reset). Good for the user and
a few testers; not for a release.

**The least permission:** see and edit events on calendars. Not mail, not
Drive. Contacts and Tasks would be asked for later, each its own addition
to the same review.

**The client's secret isn't one.** Google says an installed app can't keep
a secret; the protection is PKCE and a loopback address, so that a copied
client can't collect anybody's sign-in.

## The registration steps

Checked on Google's pages that day, signed out: the pages behind a sign-in
were read about, not seen, so a button may be worded a little differently.
The user does every step themselves. **If any page asks for a card or
billing, the user stops there.** Every console page below must show the
project "RetroPane" at its top.

| # | Page | Do | Next the user sees |
|---|---|---|---|
| 1 | accounts.google.com/signup | Make a Google account just for RetroPane. **Its address is public**: Google offers only the signed-in account's own address (or a Google Group it manages) as the support email. The password, the to keep | The new account, signed in |
| 2 | console.cloud.google.com/projectcreate | Signed in as that account only. Accept the terms if the user agrees; skip any free trial (it asks for a card). Project name `RetroPane`, Location as it is ("No organization"), **Create** | The project's dashboard, after up to a few minutes |
| 3 | console.cloud.google.com/apis/library/caldav.googleapis.com | **Enable** | The API's own page |
| 4 | .../apis/library/carddav.googleapis.com | **Enable** | The same |
| 5 | .../apis/library/tasks.googleapis.com | **Enable** | The same |
| 6 | console.cloud.google.com/auth/branding | **Get started**. App name `RetroPane`; support email: the new address; **Next**; **External** (never Personal: it is for one account and can't be changed); **Next**; contact: the new address; **Next**; tick the data policy if the user agrees; **Continue**, **Create** | The app's overview |
| 7 | console.cloud.google.com/auth/scopes | **Add or remove scopes**; paste the six lines below under "Manually add scopes"; add them; **Update**; **Save** | They stand in the page's tables |
| 8 | console.cloud.google.com/auth/clients | **Create client**; type **Desktop app**; name `LegacySync`; leave the AI agent box empty; **Create** | A window with the client ID and secret |
| 9 | that window | **Download JSON** before closing it: Google shows the secret this once. No picture of it, nothing pasted | `client_secret_....json` in Downloads |
| 10 | Windows | Win+R, `%LOCALAPPDATA%\LegacySync`, Enter; move the file there, name unchanged | The file beside `settings.txt` |
| 11 | console.cloud.google.com/auth/audience | **Publish app**, **Confirm** | "In production" |
| 12 | the chat | Says done; which class each scope got at step 7 helps | Claude gives the user one command, `legacysync google-check` |

Step 11's reason: in Testing every sign-in ends after 7 days. If Google
won't publish without a home page, it stays in Testing: **Test users**,
**Add users**, the Google address the user will sign in with, **Save**.

**Permissions, and why each:**

```
openid
https://www.googleapis.com/auth/userinfo.email
https://www.googleapis.com/auth/calendar.events
https://www.googleapis.com/auth/calendar.calendarlist.readonly
https://www.googleapis.com/auth/carddav
https://www.googleapis.com/auth/tasks
```

The first two: which account signed in (its address is where its calendars
are found). Then: see and change events; which calendars there are; see and
change contacts; see and change tasks. No mail, no Drive.

**The id and secret:** only in that file. LegacySync reads it there; Claude
never opens it; `.gitignore` refuses it. A release's build will need it
given another way: still to design.

**At the check** the user signs in with whichever Google account the user
likes and sees "Google hasn't verified this app": **Advanced**, **Go to
RetroPane**. It uses one of the 100 places. Google deletes a client unused
for six months, with an email 30 days before.

**Before release:** the web address, home page, privacy policy, video and
review (Claude makes the pages and the text; the user submits).

## Built, and what it stands on (2026-12-25)

On the PC only, never against Google: the calendar and contacts engine
(`shell/pim/src/davsync.rs`, `dav.rs`, `icspatch.rs`, `vcardpatch.rs`),
the tasks engine (`tasksync.rs`, `json.rs`) and LegacySync's
sign-in (`pc/legacysync/src/google.rs`). The first speaks CalDAV and
CardDAV, not Google's own API, so iCloud, Fastmail and Nextcloud use the same code.

- Google's CalDAV: OAuth only; the changes-only report is required after
  the first sync; no tasks and no making of calendars there. So Tasks needs
  Google's own API.
- Google's CardDAV: found from `www.googleapis.com/.well-known/carddav`,
  vCard 3.0, a new contact by POST, a sync token good for 29 days.
- A sign-in ends if unused for six months, or (with Gmail's permissions)
  when the password changes: the X51v then has to ask for it again.
- **Not known until a real sign-in:** whether `calendar.events` is enough
  for CalDAV (no Google page says; the wider `calendar` is the fallback),
  and which class of review `carddav` gets (Google's console shows it).

- **Contacts:** Google names a new contact itself, and its page doesn't say
  where the answer says the name: both ways are handled. Not known until a
  real sign-in: whether Google keeps the labels and lines we write.
- **Tasks:** Google has no word for a time of day, a repeat or a flag, so
  those stay on the X51v. A repeating task ticked at Google goes on to its
  next day here and is opened again there. The first sync brings open tasks
  only. Google's pages don't say whether a task moved to another list takes
  its steps along, or whether `If-Match` is heeded: both ways are tried.
- What is kept only on the X51v is never sent: which list, book or calendar
  new things go to is the accounts page's to say.
- **Tried** (`rp-pim`, 180 tests): edits at random on both sides with
  answers lost at random, 2,000 rounds for contacts and 3,000 for tasks;
  nothing lost, nothing there twice. With the match for a lost answer taken
  out, both tests fail.

**Known gaps:** a note LegacySync keeps past the length the X51v shows (256
bytes for an event, 400 for a contact) is cut to that here once its server
copy changes (the server keeps it whole; tasks are free of this); a contact's
picture isn't brought, and a card over 40 KB (a picture inside it, as iCloud
sends) is left out and counted; other servers' tasks (CalDAV) aren't read.

**Left:** the X51v's side (the key sealed outside the organizer's store,
which is copied to the PC in the clear; the web requests; when to sync);
the accounts page, whose look is the pick from pictures; Drive and Gmail
after.

## The pick

- **A. Register now, start the review when it works** (recommended). The
  user makes the project; Claude builds sign-in and Calendar; the user and
  testers use it under the 100 limit; then the domain, the video and the
  review.
- **B. Everything first.** Domain, pages and review before anyone uses it.
  No warning screen ever, but nothing to use until Google is done, and the
  video needs the working app anyway.
- **C. No registration.** Calendar keeps the iCal link it has (read only),
  and other services' open standard (CalDAV: iCloud, Fastmail). No Google
  sign-in at all.

## Sources

developers.google.com/identity/protocols/oauth2/limited-input-device,
oauth2/native-app, oauth2 (refresh token expiration),
developers.google.com/workspace/calendar/caldav, /people/carddav,
.../production-readiness/sensitive-scope-verification;
support.google.com/cloud/answer/13463073, /15549049, /15549945, /7454865;
developers.google.com/workspace/calendar/api/guides/quotas.
