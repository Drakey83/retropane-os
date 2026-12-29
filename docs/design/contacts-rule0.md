# Contacts, Rule 0 (version 2, 2026-11-14)

Version 1 (2026-11-13) built a list of grey rows and a plain form: phone numbers not
formatted, no capitals in names or addresses, no address help, no photos, everything
modern under "Later". The user rejected it on 2026-11-14. This version builds what
the survey found, under the rules gate's rule 6 ([app-scope.md](app-scope.md)).
Look: [design-language.md](design-language.md) version 2 (its field-aware keyboard
is where phone formatting, capitals and address suggestions live, shared by every
app). Records: the one store in **internal storage**. Plans it answers to:
[apps-and-packs.md](apps-and-packs.md) (the Contacts row; §7's sync machinery, now
for contacts too), [ui.md](ui.md) (SPB Mobile Shell's favourite contacts as large
photos), [interaction.md](interaction.md) I10 (the Contacts button opens Contacts).

## The core job

Find a person in a second, see how to reach them, and add or fix a card
without fighting the keyboard; the same people as the phone and the PC.

## What others do (findings, not the answer)

| System | What it does well | What it costs |
|---|---|---|
| Windows Mobile 5 | A card list with a letter strip; Outlook sync over ActiveSync | Plain "Last, First" rows; a long form of small fields; numbers kept as typed; no photos in the list |
| iOS Contacts 18 | A contact poster (large photo or initials on colour); an action row (message, call, mail); grouped fields; numbers formatted as typed; capitals by field | One long list; favourites live in Phone |
| Google Contacts (Android) | Coloured initials for everyone without a photo; search across every field; duplicates found and merged; address fields with Maps suggestions; CardDAV-like sync of any Google account | Needs Google for the suggestions |
| SPB Mobile Shell (WM) | Favourite contacts as a 3-across grid of large photos; an action sheet of big tiles | Photos needed for it to look right |
| Lean Linux (khard + vdirsyncer) | Plain vCards on disk, synced by CardDAV | Text only |

## Borrow and beat

| Problem | Borrowed | How ours goes further on the X51v |
|---|---|---|
| Finding someone | Google's search over every field; WM's letter strip | Search matches **initials, any part of a name, company, phone digits ignoring formatting, e-mail and city**, with the match highlighted; the letter strip shows a **large letter bubble** under the pen; the list has letter headers |
| Seeing who it is | iOS's initials on colour; SPB's photo grid | **A favourites grid** of large photos or coloured initials (3 across) at the top of the list; every row has a 36 px avatar; a person's colour is a hash of their name (never changes) |
| The card | iOS's poster and action row | A card with the photo or initials large, the name in 28 px, the company under it, then an **action row** (E-mail, Map, Copy, Send to PC) and grouped details; tapping a number or address copies it with a toast |
| Typing a number | iOS's formatting | A **phone pad** opens for phone fields; the number **formats as typed** for its country ((206) 555-0142; +44 20 7946 0958) from a compact per-region table; stored as digits plus country (E.164), shown in the region's format |
| Typing a name or address | phones' capitals by field | **Capitals at each word** in names, companies and addresses; e-mail fields get `@` and `.com` keys and no capitals |
| Typing an address | Google's Maps suggestions | **Suggestions as you type** from Photon (OpenStreetMap) over any connection, after a 300 ms pause, five answers; a tap fills street, city, state, ZIP and country; offline, a US ZIP fills city and state from a table in internal storage, and past addresses are offered |
| Where they are | Google's map link | **Map** opens the address on the radar's own map tiles (the Weather app's map work, ui.md), with a pin |
| Many fields | iOS's "add field" | Fixed groups for the common (phones, e-mails, address) with **+ add** for more of each, custom labels, birthday, anniversary, website, notes |
| Duplicates | Google's merge | Cards with the same phone or e-mail are offered as **one merge** at import or sync |
| Same people everywhere | WM's Outlook sync | **vCard 3/4 import and export** (one file or many, from the PC or the card) and **CardDAV** (iCloud, Fastmail, Nextcloud) and **Google** through the same Connections page and sync scheduler as Calendar, over any connection |
| Birthdays | phones' contact birthdays | A contact's birthday shows in Calendar's Birthdays calendar |
| The PDA's own touches | WM's Contacts button | The **Contacts button** opens Contacts (I10) |

## The design

- **Home:** large title "Contacts / 128 people", search field, the
  favourites grid (two rows of three, scrolling away with the list), then
  the list: letter header, rows of avatar, "First Last" in `ui`, company or
  the first number in secondary text. Letter strip on the right with its
  bubble. Softkeys **Back** and **New**.
- **Card:** avatar 96 px on a tinted band, name, company and title, the
  action row (four 64 px tiles), then cards: phones (label and formatted
  number), e-mails, address (multi-line, Map), birthday, notes. Softkeys
  **Back** and **Edit**.
- **Editor:** photo (choose from a picture file, cropped to a circle and
  kept small in internal storage), name fields (First, Last, Company,
  Title), then groups with + add: Phone (label picker: Mobile, Home, Work,
  custom), E-mail, Address (Street, City, State, ZIP, Country, with
  suggestions), Birthday, Website, Notes, Favourite switch. Delete asks in
  place. Softkeys **Cancel** and **Done**.

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Large title with the count; list with letter headers, avatars and secondary lines | sheet | built | apps/contacts/src/lib.rs | b1 | code | test apps/contacts/src/tests.rs::keep_both_is_remembered_and_never_asked_again (shown) |
| Favourites grid of large photos or initials | apps-and-packs: favourites | built | apps/contacts/src/lib.rs | b2 | code | test apps/contacts/src/tests.rs::the_favorites_tab_lists_the_starred_and_all_brings_everyone_back (pen) |
| Coloured initials for everyone without a photo | apps-and-packs: initials when there's no photo | built | apps/api/src/kit.rs, apps/contacts/src/lib.rs | b3 | code | test apps/contacts/src/tests.rs::the_edit_form_follows_the_stylus_and_its_rows_below_take_a_tap (shown) |
| Photos: chosen from the avatar (the card's or the editor's) out of the pictures in the photos folder on the PC, over the dock; cropped to a circle and kept small (about 6.9 KB a person: the disc only, brightness at five bits, colour at a quarter of the resolution); shown on the card, the list and the favourites; removed by a key, and with the person | apps-and-packs: photos | built | apps/contacts/src/photo.rs, apps/contacts/src/lib.rs, xtask/src/usb.rs | b4 | code | test apps/contacts/src/tests.rs::a_person_s_picture_is_chosen_from_the_avatar_kept_shown_and_removed (kept, pen, soft) |
| Photos from a picture file on the card, and from vCard PHOTO | apps-and-packs: photos | built | shell/pim/src/jpeg.rs, apps/contacts/src/io.rs, apps/contacts/src/photo.rs, shell/player/src/cardfiles.rs, apps/contacts/src/tests.rs | b5 | code | test apps/contacts/src/tests.rs::a_card_picture_is_read_in_pieces_into_a_person_s_picture (kept, pen) |
| Search over every field with the match highlighted | apps-and-packs: Fast search | built | apps/contacts/src/lib.rs, apps/contacts/src/tests.rs | b6 | code | test apps/contacts/src/tests.rs::search_by_name_initials_digits_and_city (typed) |
| Letter strip with the large letter bubble | sheet | built | apps/contacts/src/lib.rs, apps/contacts/src/tests.rs | b7 | code | test apps/contacts/src/tests.rs::the_letter_strip_starts_the_list_at_its_letter_and_a_row_opens_its_card (pen) |
| The card: the poster, the action row's Copy, and every line (three numbers, the e-mail, the address) copied by a tap or the D-pad with a COPIED mark | sheet | built | apps/contacts/src/lib.rs, apps/contacts/src/tests.rs | b8 | code | test apps/contacts/src/tests.rs::a_card_shows_every_line_and_each_copies_by_tap_or_dpad (key) |
| The card's E-mail and Send to PC keys (drawn dim until then, R210; Map is its own row below) | sheet | blocked: owner 2026-11-15 sign off without them: no mail program and no PC side for a sent card exist yet; the keys are drawn dim (R210) |  | b9 | missing |  |
| The editor: every field typed (first, last, company, three numbers, e-mail, street, city), a favourite switch, a kept person changed or deleted (asked twice) | sheet | built | apps/contacts/src/lib.rs, apps/contacts/src/tests.rs | b10 | code | test apps/contacts/src/tests.rs::the_map_key_shows_the_address_kept_found_once_and_never_stale (kept, soft, typed) |
| The list in pages: a drag or the D-pad turns the page (a letter with more people than fit was cut off) | sheet | built | apps/contacts/src/lib.rs, apps/contacts/src/tests.rs | b11 | code | test apps/contacts/src/tests.rs::a_letter_with_more_people_than_fit_goes_on_over_the_page (pen) |
| Phone pad for phone fields; numbers formatted as typed for their country, stored as E.164 | apps-and-packs: phone numbers formatted as typed | built | shell/pim/src/phone.rs, shell/core/src/keyboard.rs | b12 | code | test apps/contacts/src/tests.rs::every_field_is_typed_and_a_kept_person_is_changed_and_deleted (typed) |
| Address suggestions while typing (Photon over any connection; ZIP table and past addresses offline) | apps-and-packs: address suggestions while typing | built | shell/pim/src/net.rs, apps/contacts/src/lib.rs, xtask/src/usb.rs | b13 | code | test apps/contacts/src/tests.rs::a_suggested_address_fills_the_street_and_the_city_line |
| Capitals at each word in names, companies and addresses; e-mail keyboard | apps-and-packs: capitals at each word in names and addresses | built | shell/core/src/lib.rs | b14 | code | test apps/contacts/src/tests.rs::each_field_brings_the_keyboard_it_needs |
| Structured address, + add for more phones and e-mails, custom labels, birthday, anniversary, website | sheet | built | shell/pim/src/contact.rs, apps/contacts/src/form.rs, apps/contacts/src/lib.rs, apps/contacts/src/tests.rs | b15 | code | test apps/contacts/src/tests.rs::the_kits_ada_is_kept_by_the_keyboards_done (kept, typed) |
| Map: the address on the radar's map tiles with a pin | sheet | built | apps/contacts/src/map.rs, apps/contacts/src/lib.rs, shell/core/src/prog_map.rs, shell/today/src/main.rs, shell/pim/src/net.rs, drivers/draw/src/lib.rs | b16 | X51v | os-0038-a50-card.txt:9683 "program map: from the card, 154552 bytes: read in 70852 us, unpacked in 181740 us" |
| Duplicates offered as one merge | sheet | built | shell/pim/src/contact.rs, shell/pim/src/vcard.rs, apps/contacts/src/io.rs, apps/contacts/src/tests.rs | b17 | code | test apps/contacts/src/tests.rs::a_vcard_file_is_imported_with_its_picture_and_its_double_offered_as_one (kept, pen) |
| vCard 3 and 4 import and export | apps-and-packs: vCard import/export | built | shell/pim/src/vcard.rs, shell/pim/src/jpeg_out.rs, apps/contacts/src/io.rs, shell/player/src/cardfiles.rs, shell/today/src/main.rs, xtask/src/usb.rs | b18 | code | test apps/contacts/src/tests.rs::a_vcard_file_is_imported_with_its_picture_and_its_double_offered_as_one (kept, pen) |
| CardDAV and Google contacts sync, read and write, over any connection | apps-and-packs: online contacts (CardDAV, Google) | blocked: owner 2026-11-15 sign off without it: CalDAV, CardDAV and Google sign-in need an app registration and accounts only the user can create, and a server to test against |  | b19 | missing |  |
| Birthdays feed Calendar's Birthdays calendar | sheet | built | shell/pim/src/birthdays.rs, shell/pim/src/contact.rs, apps/calendar/src/lib.rs, shell/core/src/today_feed.rs | b20 | code | test apps/calendar/src/tests.rs::contacts_birthdays_make_the_birthdays_calendar |
| The Contacts button opens Contacts | sheet | built | shell/core/src/lib.rs, shell/core/src/tests.rs | b21 | code | test shell/core/src/tests.rs::the_program_buttons_open_their_apps_from_anywhere (key) |
| The light look: the app's own light palette (its content is drawn after the shell's look pass, so rounded shapes keep one colour edge to edge) | sheet | built | shell/core/src/lib.rs, apps/api/src/kit.rs, tools/shell-assets/accents.py | b22 | code | test xtask/src/conformance.rs::every_app_has_its_own_light_look |
| Chips and cards as rounded shapes of one colour, no glass art inside (2026-11-14) | 2026-11-14 | built | apps/api/src/kit.rs, shell/core/src/panel_art.rs | b23 | code | no test |
| Its own program, loaded when opened and released when left | 2026-11-14 | built | apps/contacts/src/main.rs, shell/today/src/program.rs | b24 | X51v | today-0240.txt:12757 "program: Contacts read in 31004 us (216064 bytes, 29696 of them read ahead on the press)," |
| Records in internal storage (the card only as the test stage's stand-in) | 2026-11-14 | blocked: owner 2026-11-15 sign off without it: internal storage waits on the flash driver; the card stands in, same code and format |  | b25 | missing |  |

## The map as built (group E, 2026-11-23; the pick A)

Mock-up: [mockups/e-map.jpg](mockups/e-map.jpg). The card's Map key opens
the address on the radar's own map (Natural Earth layers drawn once by the
dock's relay, `RPNET LAYERS`, kept on the card in `RPMAPS` beside the
radar's, coloured on the device in Paper or Night by the look), the pin in
the person's colour at the place, + and - for zooms 8-10, the address on a
glass card under it (a tap or the centre key copies it). The place rides
with the address suggestions (Photon's coordinates: no second question) and
is kept on the record (`tag::GEO`); an address typed by hand is asked once
when its map is first opened; an address changed any other way drops its
place. The picture is 16-bit (`Cmd::Pic16`: at 32 bits it was past the 2D
engine's 384 KiB picture cache). Offline with no kept map the page says so
and shows the coordinates. Addresses of every script reach the service (R382,
fixed 0adbd838).

### Version 3 (2026-11-23): records and files, as built

- **The fields:** the job title under the name; Mobile, Home and Work
  kept where every older program reads them, and **+ Add a phone / + Add
  an e-mail** under each kind for more, each with a label of its own (a
  tap on the label types it, or the strip over the keyboard offers
  Mobile, Main, Other / Home, Work, Other); the address in its five
  parts (Photon's city line split into city, state and ZIP); birthday and
  anniversary typed as digits the region's way (12/10 or 12/10/1815 in
  the US, the day first elsewhere), a day that isn't one said on its row
  ("NOT A DAY") and nothing kept until it is; a website. The store keeps
  the extras packed in one field (`tag::MORE`), so a record never runs
  out of its fields (24 since 2026-12-05; 16 before); the birthday is one number whose year 0004 means
  "no year" (`rp_pim::contact::Day`), what Calendar's Birthdays reads.
- **The card:** a line per number, e-mail (with their own labels), the
  address on two lines, the birthday with the age at the next one
  ("turns 211 next"), the anniversary, the website and the note's first
  line; more than fit go on over the page by the D-pad or a drag, with
  "1-6 of 11" on the band.
- **A label being typed keeps its number beside it** (the pick "B",
  2026-12-26, `mockups/contacts/label-row.png`): the label has 212 px, its
  start fading out as a long one goes on, and the number stands after it;
  until then typing a label hid the number. A tap on the label's part stays
  on the label, one on the number goes to the number.
- **Import and export** (the key with three dots beside the search):
  the .vcf files on the card (its root and RetroPane folder) and the PC
  (Documents\RetroPane, Downloads, the Desktop) listed together; vCard
  2.1, 3.0 and 4.0 read with every writer's labels (Apple's groups and
  1604 years, Outlook's 2.1 quoted-printable and Latin-1); what the device
  doesn't keep counted and said; export of everyone as 3.0 (Outlook
  reads no 4.0) or 4.0, to the card or the PC, written a piece at a time,
  each picture as a baseline JPEG of the kept disc (about 4 KB, read a
  pixel at a time from its pages: `rp_pim::jpeg_out`), so a picture
  survives a round trip through any phone or Outlook.
- **Pictures:** chosen from one grid that scrolls, the card's and the
  PC's together and badged (R397 design A, 2026-11-24, and R478 B,
  2026-12-25, the picks): a tap tries the picture in the person's disc as
  the card will show it, USE PICTURE keeps it, packed from the thumbnail
  with nothing fetched again (a thumbnail is the 96 px square kept). Read
  ahead of the scroll, two rows below and one above, thirty kept; each in
  a slot the store already has for such pictures, no new picture memory
  (`apps/contacts/src/chooser.rs`). From a vCard's PHOTO and from a JPEG
  on the card, read with `rp_pim::jpeg`: a camera's own Exif thumbnail
  when it covers the square (a 12-megapixel photo without reading its 4
  MB), else decoded straight to the size needed from the DCT's lowest
  frequencies, box-filtered and turned upright, in pieces; checked
  against Pillow on six kinds of file.
- **Several at once** (R692, design pick A, 2026-12-26): a name held
  half a second, or the three-dot menu, offers "Select several"; then a
  tap chooses, the person's picture turning into the check, and the
  softkeys are Cancel and Delete with the count, which asks once more
  (`apps/api/src/several.rs`, Notes' sheets too, the check in the corner).
- **Duplicates:** after an import, and from the tools page, people with
  a number or an e-mail in common are offered one pair at a time: the
  two side by side, what they share, what the one card keeps ("As one: 3
  numbers, 2 e-mails, address"); **Merge into one** keeps every field of
  both (the picture the kept one lacks moved over), **Keep both** is
  remembered and never asked again.

## WM data (wm-compat.md W1 and W4, 2026-12-05)

- **Windows Mobile 5's Contacts kept:** name parts (title, first, middle,
  last, suffix), nickname, company, department, job title, office, three
  e-mails, about 15 phone kinds, three addresses in parts, web page, IM,
  birthday, anniversary, spouse, children, assistant, manager,
  categories, notes, picture, ringtone, account IDs.
- **Kept in fields of ours:** everything Contacts shows, plus title,
  middle name, suffix, nickname, department, the address's kind (home,
  work, other, postal), categories and the UID (store tags 41-44 and
  55-59). Phone kinds: mobile, home, work in their own fields; car, text,
  video, ISDN, pager, the faxes and Main by label (vCard's TYPE both ways).
- **Kept whole:** every other line of the vCard (a second and third
  address, IM, spouse, children, assistant, manager, office, Outlook's and
  Apple's own lines, phones past eight) in the record's `KEEP` field
  (`rp_pim::keep`, 768 bytes), written back after the fields we map, so a
  contact from Outlook or a WM device goes out with all it came with. A
  save from the form keeps them (`vcard::unshown_into`).
- **Proof:** `a_windows_mobile_contact_keeps_every_field_through_the_store_and_back_out`
  (Outlook's card through the store, out as 3.0 and 4.0, in again: the
  same contact), `a_damaged_store_field_never_writes_a_broken_card`, and
  the app's `an_edit_keeps_the_windows_mobile_fields_the_form_does_not_show`.
- **Not yet:** the form showing the new fields; the ringtone per contact
  (WM kept it on the device, not in the vCard); the ActiveSync wire (W5).

## WM parity

Windows Mobile 5's Contacts on the X51v (its menus, dialogs and help:
`outres.dll.0409.mui` and `cntcs.htm` from the A08 ROM, read into
`local/research/`, findings only here), every feature and piece of
information a row (the rule since 2026-10-16, repeated 2026-12-11). The
resource file is shared with WM's phone edition; its phone-only parts
(SIM contacts, calls, speed dial, text messages, a ring tone per contact)
aren't the X51v's and have no row. Ours may show it better or in another
place; it may never be missing.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The contacts listed by name, a letter's index to jump | Contacts list; ABC tabs | built | apps/contacts/src/lib.rs | w1 | code | test apps/contacts/src/tests.rs::keep_both_is_remembered_and_never_asked_again (shown) |
| The list by company instead (ours: Settings' Sorted by: last name, first name or company; by company each company is one card under its name, no company last) | View > By Company | built | apps/contacts/src/lib.rs | w2 | code | test apps/contacts/src/tests.rs::the_list_sorts_by_first_name_or_company_and_shows_names_only (shown) |
| Names only, more to a screen (ours: Settings' Rows: 34-pixel rows of the name and first number, no picture, half again as many to a screen) | Options > Show contact names only | built | apps/contacts/src/lib.rs | w3 | code | test apps/contacts/src/tests.rs::the_list_sorts_by_first_name_or_company_and_shows_names_only (shown) |
| Find a contact by typing any part | Find a contact | built | apps/contacts/src/lib.rs | w4 | code | test apps/contacts/src/tests.rs::search_by_name_initials_digits_and_city (typed) |
| A contact's summary: its numbers, e-mail and address, each acted on | Summary tab | built | apps/contacts/src/lib.rs | w5 | code | test apps/contacts/src/tests.rs::a_card_shows_every_line_and_each_copies_by_tap_or_dpad (key) |
| Name in parts: title, first, middle, last, suffix (ours: their own rows, with the nickname; out of the way under + More fields while empty, iOS's way over Windows Mobile's dialog) | Confirm Name | built | apps/contacts/src/lib.rs, apps/contacts/src/form.rs | w6 | code | test apps/contacts/src/tests.rs::an_edit_keeps_the_windows_mobile_fields_the_form_does_not_show (kept, shown) |
| A picture | Picture | built | apps/contacts/src/photo.rs, apps/contacts/src/lib.rs | w7 | code | test apps/contacts/src/tests.rs::a_person_s_picture_is_chosen_from_the_avatar_kept_shown_and_removed (kept, pen, shown, soft) |
| Company, department, job title and office (the office kept as Outlook's own X-MS-OFFICE line, so a file read and written stays Outlook's) | Company; Department; Title; Office location | built | apps/contacts/src/lib.rs, apps/contacts/src/form.rs | w8 | code | test apps/contacts/src/tests.rs::the_kits_ada_is_kept_by_the_keyboards_done (kept, typed) |
| Phone numbers of every kind (work, home, mobile, car, pager, fax, assistant's and more), formatted for their country | Work tel, Home tel, Mobile tel and the rest | built | shell/pim/src/phone.rs, apps/contacts/src/lib.rs | w9 | code | test apps/contacts/src/tests.rs::the_kits_ada_is_kept_by_the_keyboards_done (kept, typed) |
| Several e-mail addresses | E-mail, E-mail2, E-mail3 | built | apps/contacts/src/lib.rs | w10 | code | test apps/contacts/src/tests.rs::every_field_is_typed_and_a_kept_person_is_changed_and_deleted (kept, soft) |
| Instant messaging addresses (X-MS-IMADDRESS, typed with the e-mail keyboard) | IM | built | apps/contacts/src/lib.rs, apps/contacts/src/form.rs | w11 | code | test apps/contacts/src/tests.rs::more_fields_types_the_name_parts_office_im_and_people (kept, shown) |
| Home, work and other addresses in parts (street, city, state, ZIP, country) (ours: the first address as before with its suggestions and map; a work and an other address in parts behind More fields until they hold something, kept as the record's own vCard ADR lines so a file's second and third addresses open in them and go back out as they came, an other line's type kept, any further ones kept whole; both shown on the card, the street over the rest) | Confirm Address | built | apps/contacts/src/form.rs, apps/contacts/src/lib.rs | w12 | code | test apps/contacts/src/tests.rs::the_map_key_shows_the_address_kept_found_once_and_never_stale (kept, soft, typed) |
| A web page | Web page | built | apps/contacts/src/lib.rs | w13 | code | test apps/contacts/src/tests.rs::the_kits_ada_is_kept_by_the_keyboards_done (kept, typed) |
| Birthday and anniversary (birthdays on Calendar's days) | Birthday; Anniversary | built | shell/pim/src/birthdays.rs, apps/contacts/src/lib.rs | w14 | code | test apps/contacts/src/tests.rs::the_kits_ada_is_kept_by_the_keyboards_done (kept, typed) |
| Spouse, children, assistant and manager (Outlook's X-MS- lines edited in place; on the card as lines) | Spouse; Children; Assistant; Manager | built | apps/contacts/src/lib.rs, apps/contacts/src/form.rs | w15 | code | test apps/contacts/src/tests.rs::copy_on_a_card_makes_a_new_contact_and_leaves_the_original (kept, shown) |
| Categories given to a contact; the list shown by category (ours: typed as "a, b", shown on the card; a category's name typed in the search shows its people, no filter menu to open) | Categories; Filter | built | apps/contacts/src/lib.rs | w16 | code | test apps/contacts/src/tests.rs::an_edit_keeps_the_windows_mobile_fields_the_form_does_not_show (kept, shown) |
| Notes written on a contact (typed in sentences; a longer note from the PC is never cut by an edit) | Notes tab | built | apps/contacts/src/lib.rs | w17 | code | test apps/contacts/src/tests.rs::a_note_is_typed_and_a_long_one_from_the_pc_is_never_cut (kept, typed) |
| A copy of a contact made (the card's menu: Copy opens a new contact with everything this one has, no UID twice, since Outlook matches by it) | Copy Contact | built | apps/contacts/src/lib.rs | w18 | code | test apps/contacts/src/tests.rs::copy_on_a_card_makes_a_new_contact_and_leaves_the_original (kept, shown) |
| Delete a contact | Delete Contact | built | apps/contacts/src/lib.rs | w19 | code | test apps/contacts/src/tests.rs::a_person_s_picture_is_chosen_from_the_avatar_kept_shown_and_removed (soft) |
| Send a contact by e-mail | Send Contact | blocked: owner 2026-11-15 sign off without them: no mail program and no PC side for a sent card exist yet; the keys are drawn dim (R210) |  | w20 | missing |  |
| Beam a contact | Beam Contact | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses (HID, A2DP, AVRCP, HFP and HSP only); the secure dongle's, later |  | w21 | missing |  |
| Find someone in the company's directory | Company Directory | blocked: owner 2026-11-15 sign off without it: Exchange and online accounts need an app registration and accounts only the user can create, and a server to test against |  | w22 | missing |  |
| The area code for new numbers (ours: the region's country, numbers formatted as typed) | Options > Country/Region | built | shell/pim/src/phone.rs | w23 | code | test apps/contacts/src/tests.rs::a_card_shows_every_line_and_each_copies_by_tap_or_dpad (shown) |
| Contacts from the PC's Outlook kept and sent back (ours: vCard 3 and 4 files from the PC or the card, Outlook's own lines kept whole) | ActiveSync | built | shell/pim/src/vcard.rs, apps/contacts/src/io.rs | w24 | code | test apps/contacts/src/tests.rs::a_vcard_file_is_imported_with_its_picture_and_its_double_offered_as_one (kept, pen) |
| The Contacts button opens Contacts | Program button | built | shell/core/src/lib.rs | w25 | code | test shell/core/src/tests.rs::the_program_buttons_open_their_apps_from_anywhere (key) |
| Several contacts deleted at once | Delete Contact | blocked: owner 2026-12-25 design decisions are the user's, asked before building: how several people are chosen at once (found 2026-12-25: this was marked built with no code) |  | w26 | missing |  |

## What would overturn it

- The favourites grid pushing the list too far down for the user:
  then it folds to one row of five small avatars.
- Photon refusing as-you-type use from the device's volume: then the PC
  relay keeps a local Photon index of the user's region, or a keyed
  service the pick is.
