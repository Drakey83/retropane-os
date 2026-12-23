# The campaign bot's routes taught by a speedrun (R782)

`cargo xtask hl-demo-routes` (xtask/src/hldemo.rs): 90 demos, 69 minutes of play, 122 map visits in the run; 63 of the generated routes' 105 visits take the demo's path, the rest keep their own (why, per visit, below). The bot reads them from `target/hl-route/rpbot-demo.txt` (`cargo xtask hl-bot` takes it when it is newer than `rpbot.txt`).

| map | from | to | route |
|---|---|---|---|
| c0a0 | (start) | c0a0a | generated (no demo visit) |
| c0a0a | c0a0 | c0a0b | generated (no demo visit) |
| c0a0b | c0a0a | c0a0c | generated (no demo visit) |
| c0a0c | c0a0b | c0a0d | generated (no demo visit) |
| c0a0d | c0a0c | c0a0e | generated (no demo visit) |
| c0a0e | c0a0d | c1a0 | generated (no demo visit) |
| c1a0 | c0a0e | c1a0d | the demo's, 16 points, 2396 units, back on the generated route before the exit |
| c1a0d | c1a0 | c1a0a | the demo's, 23 points, 4814 units |
| c1a0a | c1a0d | c1a0b | the demo's, 41 points, 6662 units |
| c1a0b | c1a0a | c1a0e | the demo's, 48 points, 4920 units |
| c1a0e | c1a0b | c1a0c | the demo's, 33 points, 3051 units, back on the generated route before the exit |
| c1a0c | c1a0e | c1a1 | generated (the demo's path never meets the generated route (997 units from its entry)) |
| c1a1 | c1a0c | c1a1a | the demo's, 57 points, 7102 units |
| c1a1a | c1a1 | c1a1f | the demo's, 13 points, 2334 units, back on the generated route before the exit |
| c1a1f | c1a1a | c1a1b | the demo's, 48 points, 4546 units |
| c1a1b | c1a1f | c1a1c | generated (the demo's path never meets the generated route (118 units from its entry)) |
| c1a1c | c1a1b | c1a1d | the demo's, 60 points, 9117 units, back on the generated route before the exit |
| c1a1d | c1a1c | c1a1c | the demo's, 54 points, 5790 units |
| c1a1c | c1a1d | c1a2 | generated (the demo's path never meets the generated route (310 units from its entry)) |
| c1a2 | c1a1c | c1a2a | the demo's, 98 points, 7982 units, back on the generated route before the exit |
| c1a2a | c1a2 | c1a2b | generated (the demo's path: a teleport or a load 56% of the way in) |
| c1a2b | c1a2a | c1a2c | generated (the demo goes on to c1a3 (a shortcut)) |
| c1a2c | c1a2b | c1a2b | generated (no demo visit) |
| c1a2b | c1a2c | c1a3 | the demo's, 25 points, 3609 units, back on the generated route before the exit |
| c1a3 | c1a2b | c1a3d | generated (the demo goes on to c1a4 (a shortcut)) |
| c1a3d | c1a3 | c1a3a | generated (no demo visit) |
| c1a3a | c1a3d | c1a3b | generated (no demo visit) |
| c1a3b | c1a3a | c1a3c | generated (no demo visit) |
| c1a3c | c1a3b | c1a3 | generated (no demo visit) |
| c1a3 | c1a3c | c1a4 | the demo's, 19 points, 1744 units |
| c1a4 | c1a3 | c1a4k | the demo's, 71 points, 19842 units |
| c1a4k | c1a4 | c1a4b | the demo's, 135 points, 6472 units |
| c1a4b | c1a4k | c1a4d | generated (the demo goes on to c1a4i (a shortcut)) |
| c1a4d | c1a4b | c1a4e | generated (the demo goes on to c1a4b (a shortcut)) |
| c1a4e | c1a4d | c1a4d | generated (the demo's path ends away from the exit and never comes back to the generated route) |
| c1a4d | c1a4e | c1a4b | the demo's, 5 points, 697 units |
| c1a4b | c1a4d | c1a4f | generated (the demo goes on to c1a4i (a shortcut)) |
| c1a4f | c1a4b | c1a4b | the demo's, 134 points, 19116 units |
| c1a4b | c1a4f | c1a4i | the demo's, 10 points, 1722 units, back on the generated route before the exit |
| c1a4i | c1a4b | c1a4g | the demo's, 93 points, 10721 units |
| c1a4g | c1a4i | c1a4j | the demo's, 81 points, 12910 units |
| c1a4j | c1a4g | c2a1 | the demo's, 29 points, 3755 units, back on the generated route before the exit |
| c2a1 | c1a4j | c2a1b | generated (the demo goes on to c2a2 (a shortcut)) |
| c2a1b | c2a1 | c2a1a | generated (no demo visit) |
| c2a1a | c2a1b | c2a1b | generated (no demo visit) |
| c2a1b | c2a1a | c2a1 | generated (no demo visit) |
| c2a1 | c2a1b | c2a2 | generated (the demo's path never meets the generated route (3637 units from its entry)) |
| c2a2 | c2a1 | c2a2a | the demo's, 28 points, 4080 units |
| c2a2a | c2a2 | c2a2b1 | the demo's, 42 points, 2788 units |
| c2a2b1 | c2a2a | c2a2c | the demo's, 72 points, 7673 units, back on the generated route before the exit |
| c2a2c | c2a2b1 | c2a2d | generated (the demo's path never meets the generated route (2096 units from its entry)) |
| c2a2d | c2a2c | c2a2e | the demo's, 102 points, 11074 units |
| c2a2e | c2a2d | c2a2f | the demo's, 133 points, 23295 units |
| c2a2f | c2a2e | c2a2g | the demo's, 15 points, 2053 units, back on the generated route before the exit |
| c2a2g | c2a2f | c2a3 | the demo's, 32 points, 1908 units |
| c2a3 | c2a2g | c2a3a | the demo's, 28 points, 6008 units |
| c2a3a | c2a3 | c2a3b | the demo's, 40 points, 5970 units, back on the generated route before the exit |
| c2a3b | c2a3a | c2a3c | the demo's, 139 points, 11035 units |
| c2a3c | c2a3b | c2a3d | the demo's, 45 points, 5213 units, back on the generated route before the exit |
| c2a3d | c2a3c | c2a3e | generated (the demo's path never meets the generated route (4532 units from its entry)) |
| c2a3e | c2a3d | c2a4 | generated (the demo goes on to c2a4a (a shortcut)) |
| c2a4 | c2a3e | c2a4a | the demo's, 57 points, 6185 units |
| c2a4a | c2a4 | c2a4b | the demo's, 37 points, 4658 units |
| c2a4b | c2a4a | c2a4c | the demo's, 157 points, 14529 units |
| c2a4c | c2a4b | c2a4d | the demo's, 131 points, 12601 units |
| c2a4d | c2a4c | c2a4e | the demo's, 56 points, 7131 units |
| c2a4e | c2a4d | c2a4f | the demo's, 106 points, 15482 units, back on the generated route before the exit |
| c2a4f | c2a4e | c2a4e | the demo's, 3 points, 442 units, back on the generated route before the exit |
| c2a4e | c2a4f | c2a4g | the demo's, 45 points, 8342 units |
| c2a4g | c2a4e | c2a5 | the demo's, 14 points, 2091 units |
| c2a5 | c2a4g | c2a5w | the demo's, 47 points, 9443 units |
| c2a5w | c2a5 | c2a5x | the demo's, 63 points, 10537 units |
| c2a5x | c2a5w | c2a5a | the demo's, 4 points, 631 units |
| c2a5a | c2a5x | c2a5b | the demo's, 103 points, 10720 units |
| c2a5b | c2a5a | c2a5c | the demo's, 61 points, 7288 units, back on the generated route before the exit |
| c2a5c | c2a5b | c2a5d | the demo's, 57 points, 5197 units |
| c2a5d | c2a5c | c2a5e | the demo's, 57 points, 5408 units |
| c2a5e | c2a5d | c2a5f | the demo's, 198 points, 23396 units |
| c2a5f | c2a5e | c2a5g | the demo's, 84 points, 11282 units |
| c2a5g | c2a5f | c3a1 | the demo's, 91 points, 13483 units |
| c3a1 | c2a5g | c3a1a | the demo's, 52 points, 5735 units |
| c3a1a | c3a1 | c3a1b | the demo's, 66 points, 7183 units |
| c3a1b | c3a1a | c3a2e | the demo's, 46 points, 5501 units, back on the generated route before the exit |
| c3a2e | c3a1b | c3a2 | the demo's, 105 points, 12421 units |
| c3a2 | c3a2e | c3a2a | the demo's, 57 points, 5267 units |
| c3a2a | c3a2 | c3a2b | the demo's, 364 points, 39914 units |
| c3a2b | c3a2a | c3a2c | the demo's, 5 points, 843 units, back on the generated route before the exit |
| c3a2c | c3a2b | c3a2d | generated (the demo's path never meets the generated route (1878 units from its entry)) |
| c3a2d | c3a2c | c4a1 | generated (the demo's path: a teleport or a load 80% of the way in) |
| c4a1 | c3a2d | c4a2 | the demo's, 74 points, 8910 units |
| c4a2 | c4a1 | c4a2a | the demo's, 35 points, 7324 units |
| c4a2a | c4a2 | c4a2b | the demo's, 11 points, 1855 units, back on the generated route before the exit |
| c4a2b | c4a2a | c4a1a | the demo's, 28 points, 3658 units |
| c4a1a | c4a2b | c4a1b | generated (the demo's path meets the generated route only at one place) |
| c4a1b | c4a1a | c4a1c | generated (the demo's path never meets the generated route (1367 units from its entry)) |
| c4a1c | c4a1b | c4a1d | generated (the demo's path never meets the generated route (799 units from its entry)) |
| c4a1d | c4a1c | c4a1e | the demo's, 7 points, 609 units |
| c4a1e | c4a1d | c4a1f | generated (the demo's path: a teleport or a load 99% of the way in) |
| c4a1f | c4a1e | c4a3 | generated (the demo's path never meets the generated route (1752 units from its entry)) |
| c4a3 | c4a1f | c5a1 | generated (the demo goes on to nothing (a shortcut)) |
| c1a2d | c1a2 | c1a2 | generated (no demo visit) |
| c2a2b2 | c2a2a | c2a2a | generated (no demo visit) |
| c2a2h | c2a2g | c2a2g | generated (the demo's path ends away from the exit and never comes back to the generated route) |
| c3a2f | c3a2c | c3a2c | generated (the demo's path: a teleport or a load 100% of the way in) |
| c5a1 | c4a3 | (end) | generated (no demo visit) |
