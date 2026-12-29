# The whole station list in ROM (R1121)

Decided 2026-12-25: the whole packed list in the installed set,
searched with no network and no card, with Popular, Genres and Places made
from it. Built 2026-12-25 and tried on the PC; compiled for the X51v, not yet run
there or in the emulator. Not for
kit 20.

Must hold: a search answers at once; nothing is loaded twice; no worse than
today's speed; a file of the installed set, not in RAM and not inside
os.bin; nothing may assume a card.

## The change from the plan: each station packed by itself

The plan said 16 KB pieces. Matches are spread over the whole list, so
showing 50 can mean unpacking up to 50 pieces, and checking candidates more.
Instead one table of common text is made on the PC for the whole list, and
each station is a short run of codes into it, unpacked alone.

Measured on the whole directory of 2026-12-25 (64,785 stations, 5,887,253 B
of text with the ids taken out), by a trial packer of ours for the codes and
zlib for the pieces:

| How the text is packed | Size | To show 50 matches |
|---|---|---|
| deflate, 16 KB pieces, as planned | 1,993,118 B | up to 50 pieces, 800 KB unpacked |
| deflate, 16 KB pieces, a column a field | 1,958,455 B | the same |
| **a table of 8,192, each station alone (taken)** | **1,810,481 B** | 50 stations, about 5 KB |
| a table of 16,384, each station alone | 1,681,889 B | the same |

Smaller and less to unpack, so there is no trade to weigh. What it costs is
the table in RAM: 32 KB, held only while the radio's lists or its search are
open and given back after. (16,384 entries would save 129 KB of ROM for 32 KB
more RAM; RAM is the scarcer. Agreed with the OS-size session, 2026-12-25.)

Iterate: a general packer (deflate, LZ4) must work in pieces because it
learns as it goes. The whole list is known on the PC, so the learning is
done there, once.

## The file

`RetroPane/Radio/stations.rpr`, made by `xtask/src/radiorom.rs`, read by
`rp_player::radiorom`. The whole directory of 2026-12-25, 64,790 stations,
by the real tool:

| Part | Size |
|---|---|
| Station text, most voted first | 1,810,044 B |
| Ids, 16 raw bytes each (most are random, so they can't shrink) | 1,036,640 B |
| Each station's length, a byte | 64,790 B |
| Where each group of 32 stations begins | 8,100 B |
| Words, with where each block of them begins | 697,117 B |
| Popular, Genres, Places as station numbers | 7,671 B |
| The table, 8,192 entries, and the header | 33,878 B |
| **All** | **3,658,240 B** (estimated: 3.8 MB) |

Today's catalog on the card is 13,987,464 B. Every station packed was
unpacked again on the PC and came back exactly.

A station's length, id and text lie together, 32 stations to a group, so a
station is one read, and so are its neighbors.

## A search

1. The words are in blocks of 2 KB, their first letters in an index. The
   blocks holding the word (or every word it begins) are read.
2. Each station with it is one bit of a map, 10 KB (room for 81,920 stations). A
   second word has its own map, and only what is in both stays.
3. The page's 50 are the first 50 bits, since the stations are in order of
   votes. Only those are unpacked.

The design had the word lists walked together instead. The maps replaced it:
two letters can mean hundreds of words, whose lists would each need a place
kept, while a map takes any number of them in the same 10 KB.

Read on the PC from the real list, the answers the same as a plain scan's:

| Asked | Found | Reads | Bytes read |
|---|---|---|---|
| radio | 27,423 | 16 | 14,220 |
| ra | 28,676 | 18 | 18,316 |
| fm | 11,970 | 12 | 7,859 |
| jazz | 1,231 | 10 | 3,799 |
| kexp | 5 | 9 | 2,208 |
| smooth jazz | 217 | 19 | 5,958 |
| bbc radio | 15 | 26 | 18,038 |

(The search alone; a page of 50 is read after it.)

A page of 50 stations then takes, read from the same list:

| Page | Reads | Bytes read |
|---|---|---|
| Popular | 18 | 11,369 |
| Jazz, from Genres | 36 (85 at first) | 53,477 |
| Places, from the 31st | 16 (65 at first) | 23,636 |
| a search's second page | 6 | 9,530 |

At first each station's number in a genre or a country was a read of its own,
3 bytes, 50 to a page; now they are one. What is left is the stations: a
genre's are spread over the list, a group's read for most of them. The
emulator's and the X51v's times say whether that needs doing better.

**RAM: 56 KB while the radio is open,** the kernel's the rest of the time:
the 32 KB table, 20 KB for the two
maps, and 2 KB the words are read into, in whole pages. The design had not
counted the last two.

## Where it is used

`shell/today/src/osrom.rs`, asked by `osdir.rs`. A list or a search the card
already answers is answered as before, since the card's has the day's
changes. The installed set answers when there is nothing else: no card, no
network, or a list not read yet. The set is on the card until the install
(R1124); nothing here assumes the card stays.

## A refresh

**Not built.** Until it is, the changes stay with the card's own catalog,
and with no card the list is as old as the install.

As picked for R1055: changes in a small file, laid over by station number.
It is in the OS's own store once that exists (R676). Until then it is on the
card if there is one, and with none it lasts the session in RAM.

## To measure before it replaces today's (no time is measured yet)

Each in the emulator for correctness and instruction counts, then on the
X51v, where the times count:

- one station unpacked; 50 unpacked;
- a search for a rare word, "radio", two words together, and two letters;
- the reads each takes, since it is read from the card for now;
- RAM while searching, the table included;
- the same searches on today's list, for "no worse than today".
