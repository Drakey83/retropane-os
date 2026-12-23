# Half-Life campaign routes (`cargo xtask hl-route`)

The campaign bot's routes (R737, the roadmap's 7h7; design/hl-campaign-test.md "The campaign bot"), worked out from the owner's own maps: each map's collision hulls and its trigger chains. Generated; the routes themselves stay in `target/hl-route` (worked from Valve's maps).

**65 of 105 visits reach their exit** (96 campaign maps, walked from c0a0 through their own level changes).

**60 of 96 campaign maps have a route** (a visit that reaches its exit). Never entered by the walk: none.

| # | Map | From | To | Reached | Length | Uses | Moves | Notes |
|---|---|---|---|---|---|---|---|---|
| 0 | c0a0 | start | c0a0a | yes | 11405 | 0 |  |  |
| 1 | c0a0a | c0a0 | c0a0b | yes | 11620 | 0 | jump 1 |  |
| 2 | c0a0b | c0a0a | c0a0c | **no** | 16134 | 0 | door 6, drop 5, jump 7 | at the edge: func_door mountain1, func_door mountain1, func_wall, func_wall; no way to: change level (aim -192 -2366 -1540; from -2388 3164 -481, 243707 of 324675 places reachable, nearest 780 -2204 -2000); nearest 1087 units |
| 3 | c0a0c | c0a0b | c0a0d | **no** | 12323 | 0 | door 12, drop 2, jump 5 | at the edge: func_door doors2, func_wall, func_door doors2, func_door doors2; no way to: change level (aim 1674 212 1490; from -116 252 1569, 239748 of 284073 places reachable, nearest 1676 308 1347); nearest 172 units |
| 4 | c0a0d | c0a0c | c0a0e | **no** | 9746 | 0 | crouch 371, drop 2, jump 1 | at the edge: func_pushable, func_wall, func_trackautochange goingdown, func_wall; no way to: change level (aim -530 -620 76; from 3492 2164 1569, 162728 of 195418 places reachable, nearest -1084 -620 -13); nearest 561 units |
| 5 | c0a0e | c0a0d | c1a0 | **no** | 1781 | 0 | door 9, drop 1, jump 2 | the entry is a ride's: the route starts where it ends; at the edge: func_wall, func_wall, func_door_rotating, func_wall; no way to: change level (aim -2491 -587 -108; from -1124 -612 -13, 57729 of 79032 places reachable, nearest -2572 -588 -227); nearest 144 units |
| 6 | c1a0 | c0a0e | c1a0d | yes | 2454 | 0 | door 9, jump 1 | door doors opens by itself or a scene: wait; door doorbars opens by itself or a scene: wait |
| 7 | c1a0d | c1a0 | c1a0a | yes | 2650 | 2 | door 15, drop 1 |  |
| 8 | c1a0a | c1a0d | c1a0b | yes | 6201 | 6 | door 31, drop 2 |  |
| 9 | c1a0b | c1a0a | c1a0e | yes | 1888 | 2 | door 5, drop 1, jump 1 |  |
| 10 | c1a0e | c1a0b | c1a0c | **no** | 3037 | 0 | climb 1, door 8, drop 1, jump 3, lift 1 | at the edge: func_rotating p_1, func_train zap1, func_wall, func_wall; no way to: change level (aim 1668 1074 594; from 1484 -156 -348, 23715 of 79123 places reachable, nearest 1660 812 41); nearest 612 units |
| 11 | c1a0c | c1a0e | c1a1 | **no** | 1403 | 0 | drop 1 | at the edge: func_wall, func_wall, func_wall, func_wall; no way to: change level (aim 574 984 -64; from 1788 900 392, 16297 of 49823 places reachable, nearest 1156 828 -344); nearest 664 units |
| 12 | c1a1 | c1a0c | c1a1a | yes | 6367 | 1 | break 10, climb 1, crouch 3, door 6 |  |
| 13 | c1a1a | c1a1 | c1a1f | yes | 2510 | 1 | door 4 |  |
| 14 | c1a1f | c1a1a | c1a1b | yes | 4532 | 0 | crouch 31, drop 2, jump 1 |  |
| 15 | c1a1b | c1a1f | c1a1c | **no** | 27 | 0 | crouch 3 | at the edge: func_rotating; no way to: change level (aim 1900 -1124 -168; from -336 -156 -88, 10 of 35756 places reachable, nearest -312 -164 -88); nearest 2413 units |
| 16 | c1a1c | c1a1b | c1a1d | yes | 10134 | 0 | break 6, crouch 21, door 10, drop 2, jump 8 |  |
| 17 | c1a1d | c1a1c | c1a1c | yes | 120 | 0 |  |  |
| 18 | c1a1c | c1a1d | c1a2 | **no** | 299 | 0 |  | at the edge: func_pushable, func_wall, func_wall, func_door_rotating; no way to: change level (aim -1512 1430 -2595; from -1092 1132 -3040, 22927 of 91432 places reachable, nearest -1100 1428 -3040); nearest 606 units |
| 19 | c1a2 | c1a1c | c1a2a | yes | 6025 | 3 | break 16, crouch 136, door 12, drop 2, jump 3 |  |
| 20 | c1a2a | c1a2 | c1a2b | yes | 4540 | 0 | climb 1, jump 1 |  |
| 21 | c1a2b | c1a2a | c1a2c | yes | 4230 | 0 | break 9, crouch 1, drop 2, jump 2 |  |
| 22 | c1a2c | c1a2b | c1a2b | yes | 91 | 0 |  |  |
| 23 | c1a2b | c1a2c | c1a3 | **no** | 5675 | 0 | break 9, door 8 | at the edge: func_button, func_breakable, func_breakable, func_breakable; no way to: change level (aim -386 -1569 1659; from -776 -1596 0, 46726 of 54414 places reachable, nearest -184 -1572 384); nearest 1291 units |
| 24 | c1a3 | c1a2b | c1a3d | yes | 8005 | 4 | door 27, drop 1, jump 6 |  |
| 25 | c1a3d | c1a3 | c1a3a | **no** | 3964 | 0 | climb 2, door 108, jump 3, lift 1 | at the edge: func_wall dontmove, func_wall dontmove, func_door dontmove, func_door dontmove; no way to: change level (aim 1376 -1096 1152; from 576 -604 768, 15381 of 18074 places reachable, nearest 1376 -1164 1280); nearest 145 units |
| 26 | c1a3a | c1a3d | c1a3b | yes | 14869 | 2 | door 17, drop 2, jump 4, lift 1 |  |
| 27 | c1a3b | c1a3a | c1a3c | **no** | 1682 | 0 | drop 1 | at the edge: func_ladder, func_wall, func_wall, func_breakable; no way to: change level (aim -928 -1580 368; from 188 -900 640, 935176 of 957673 places reachable, nearest -932 -1572 576); nearest 208 units |
| 28 | c1a3c | c1a3b | c1a3 | yes | 1827 | 1 | door 6, drop 1, jump 1 |  |
| 29 | c1a3 | c1a3c | c1a4 | yes | 4459 | 1 | break 6, climb 1, crouch 204, door 9, drop 4, jump 2 |  |
| 30 | c1a4 | c1a3 | c1a4k | yes | 19938 | 0 | break 10, climb 1, crouch 32, drop 3, jump 3 |  |
| 31 | c1a4k | c1a4 | c1a4b | **no** | 5401 | 0 | climb 1, crouch 1, drop 2, jump 3, lift 1 | at the edge: func_button, func_wall, func_wall, func_wall; no way to: change level (aim -2664 -911 -1662; from -2020 -2331 -3238, 73463 of 79905 places reachable, nearest -2668 -795 -1512); nearest 190 units |
| 32 | c1a4b | c1a4k | c1a4d | **no** | 4494 | 0 | drop 1 | at the edge: func_wall, func_rot_button, func_door c1a4idoor1, func_wall; no way to: change level (aim -2649 -786 -1022; from -637 -3448 -1006, 75182 of 105595 places reachable, nearest -1885 -864 -2418); nearest 1593 units |
| 33 | c1a4d | c1a4b | c1a4e | yes | 2869 | 0 | drop 1, jump 3 |  |
| 34 | c1a4e | c1a4d | c1a4d | yes | 178 | 0 |  |  |
| 35 | c1a4d | c1a4e | c1a4b | yes | 6603 | 0 | climb 2, drop 1, jump 1 |  |
| 36 | c1a4b | c1a4d | c1a4f | **no** | 4739 | 0 | crouch 6, drop 2 | at the edge: func_wall, func_door c1a4bdoor3, func_wall, func_wall; no way to: change level (aim 6 813 -1243; from -2653 -1048 -926, 75632 of 105595 places reachable, nearest -245 40 -2418); nearest 1429 units |
| 37 | c1a4f | c1a4b | c1a4b | yes | 504 | 0 | jump 1 |  |
| 38 | c1a4b | c1a4f | c1a4i | **no** | 2002 | 0 | jump 2 | at the edge: func_wall, func_rot_button, func_door c1a4bdoor5, func_wall; no way to: change level (aim -58 -1100 -951; from -301 856 -1266, 72904 of 105595 places reachable, nearest -373 -608 -1382); nearest 726 units |
| 39 | c1a4i | c1a4b | c1a4g | yes | 1887 | 0 | climb 2, drop 2, jump 1 |  |
| 40 | c1a4g | c1a4i | c1a4j | **no** | 6603 | 0 | crouch 3, drop 5, jump 2 | at the edge: func_wall, func_wall, momentary_rot_button, func_pushable; no way to: change level (aim 2812 -1406 -2548; from -596 -1296 -271, 78501 of 93959 places reachable, nearest 1556 -1312 -2544); nearest 1260 units |
| 41 | c1a4j | c1a4g | c2a1 | yes | 1060 | 0 | drop 3 |  |
| 42 | c2a1 | c1a4j | c2a1b | yes | 4617 | 0 | drop 1 |  |
| 43 | c2a1b | c2a1 | c2a1a | yes | 3717 | 1 | climb 2, door 4 |  |
| 44 | c2a1a | c2a1b | c2a1b | yes | 120 | 0 | crouch 15 |  |
| 45 | c2a1b | c2a1a | c2a1 | yes | 3691 | 1 | door 4, drop 2 |  |
| 46 | c2a1 | c2a1b | c2a2 | yes | 8682 | 0 | break 9, climb 1, crouch 1, door 5, drop 1, jump 1 | door crate_barrier opens by itself or a scene: wait |
| 47 | c2a2 | c2a1 | c2a2a | yes | 3964 | 0 | drop 1 |  |
| 48 | c2a2a | c2a2 | c2a2b1 | yes | 6774 | 0 | lift 1 |  |
| 49 | c2a2b1 | c2a2a | c2a2c | yes | 6029 | 0 | climb 1, drop 1, jump 1, lift 1 |  |
| 50 | c2a2c | c2a2b1 | c2a2d | yes | 3163 | 0 |  |  |
| 51 | c2a2d | c2a2c | c2a2e | yes | 7913 | 2 | door 14, drop 1, jump 1, lift 1 |  |
| 52 | c2a2e | c2a2d | c2a2f | **no** | 6131 | 0 | lift 2 | at the edge: func_breakable, func_breakable, func_wall, func_trackchange trainlift2; no way to: change level (aim -524 -2836 560; from -132 2164 -628, 100109 of 145479 places reachable, nearest -764 -1932 -628); nearest 1512 units |
| 53 | c2a2f | c2a2e | c2a2g | yes | 5134 | 0 | climb 1, drop 1, lift 1 |  |
| 54 | c2a2g | c2a2f | c2a3 | yes | 7028 | 0 | door 8, drop 2, jump 3 | door tblast2 opens by itself or a scene: wait |
| 55 | c2a3 | c2a2g | c2a3a | yes | 4630 | 0 | door 6, drop 4 |  |
| 56 | c2a3a | c2a3 | c2a3b | yes | 7613 | 1 | crouch 27, door 6, drop 1, jump 2 |  |
| 57 | c2a3b | c2a3a | c2a3c | **no** | 6825 | 0 | door 6, jump 8 | at the edge: func_wall, func_pushable, func_wall, func_train generator; no way to: change level (aim -640 2152 1176; from 1504 1672 912, 55100 of 82726 places reachable, nearest -384 2136 824); nearest 436 units |
| 58 | c2a3c | c2a3b | c2a3d | yes | 4806 | 1 | break 6, crouch 2, door 6, drop 2, jump 1 |  |
| 59 | c2a3d | c2a3c | c2a3e | yes | 8596 | 2 | door 7, drop 1, jump 3, lift 1 |  |
| 60 | c2a3e | c2a3d | c2a4 | yes | 1612 | 1 | climb 1, crouch 21, door 7, drop 2, jump 1 | door intro_box opens by itself or a scene: wait |
| 61 | c2a4 | c2a3e | c2a4a | yes | 5718 | 0 | crouch 61, drop 1, jump 2, lift 2 |  |
| 62 | c2a4a | c2a4 | c2a4b | yes | 6361 | 1 | break 6, climb 1, crouch 187, door 5, drop 2, jump 1 |  |
| 63 | c2a4b | c2a4a | c2a4c | **no** | 4943 | 0 | crouch 38, drop 4, jump 2 | at the edge: func_conveyor rightconv, func_rot_button, func_conveyor middleconv, func_rot_button; no way to: change level (aim -424 -2624 -392; from 924 92 -188, 53265 of 74963 places reachable, nearest -612 -1708 -944); nearest 1086 units |
| 64 | c2a4c | c2a4b | c2a4d | **no** | 1116 | 0 | jump 2 | at the edge: func_wall, func_ladder, func_conveyor, func_conveyor; no way to: change level (aim -48 -2776 -1328; from -1452 -836 -448, 10704 of 119450 places reachable, nearest -548 -1052 -832); nearest 1862 units |
| 65 | c2a4d | c2a4c | c2a4e | yes | 6091 | 3 | climb 1, door 27 | door doubledoors opens by itself or a scene: wait |
| 66 | c2a4e | c2a4d | c2a4f | yes | 4238 | 2 | crouch 3, door 7, drop 1 | the level change is fired by the map itself: wait |
| 67 | c2a4f | c2a4e | c2a4e | yes | 450 | 0 |  |  |
| 68 | c2a4e | c2a4f | c2a4g | yes | 3502 | 3 | door 41 |  |
| 69 | c2a4g | c2a4e | c2a5 | yes | 1913 | 1 | break 13, door 7 |  |
| 70 | c2a5 | c2a4g | c2a5w | yes | 7919 | 1 | door 7, drop 8, jump 5 |  |
| 71 | c2a5w | c2a5 | c2a5x | yes | 5467 | 0 | climb 1, crouch 14, drop 1, jump 7 |  |
| 72 | c2a5x | c2a5w | c2a5a | yes | 3855 | 0 | drop 1, jump 5 |  |
| 73 | c2a5a | c2a5x | c2a5b | yes | 8740 | 0 | climb 2, crouch 178, drop 6, jump 9 |  |
| 74 | c2a5b | c2a5a | c2a5c | **no** | 5702 | 0 | climb 1, crouch 98, door 13, drop 1, jump 2 | the level change is fired by the map itself: wait; at the edge: func_door enddoor, func_breakable, func_tankrocket brad_turret, func_breakable; no way to: change level (aim -2056 2432 64; from 300 1092 -114, 81873 of 116751 places reachable, nearest -2060 2428 -208); nearest 272 units |
| 75 | c2a5c | c2a5b | c2a5d | yes | 6008 | 0 | crouch 43, drop 1, jump 8 |  |
| 76 | c2a5d | c2a5c | c2a5e | yes | 4018 | 0 | break 10, door 4, jump 1, lift 1 |  |
| 77 | c2a5e | c2a5d | c2a5f | **no** | 9750 | 0 | door 6, drop 1 | at the edge: func_breakable agrunt_breakout_kill, func_breakable, func_breakable, func_wall; no way to: change level (aim -808 -2448 -1584; from -2556 -908 -2168, 134467 of 1088741 places reachable, nearest -932 -1788 -1696); nearest 681 units |
| 78 | c2a5f | c2a5e | c2a5g | **no** | 2594 | 0 | crouch 1 | at the edge: func_wall, func_wall, func_door pod_pop_1, func_wall; no way to: change level (aim -761 366 -1762; from 564 2672 -1696, 27163 of 187236 places reachable, nearest -620 688 -1536); nearest 418 units |
| 79 | c2a5g | c2a5f | c3a1 | **no** | 8476 | 0 | door 20 | at the edge: func_wall_toggle powerbox_shards, func_door_rotating powerbox_shards, func_wall_toggle powerbox_shards, func_breakable; no way to: change level (aim 2574 2360 -1812; from 1114 -2318 -1808, 116051 of 186585 places reachable, nearest 1770 2354 -1829); nearest 804 units |
| 80 | c3a1 | c2a5g | c3a1a | **no** | 5560 | 0 | climb 1, jump 2 | at the edge: func_ladder, func_door_rotating sewlid, func_ladder, func_breakable snarkegg5; no way to: change level (aim -2008 12 152; from 832 756 612, 80597 of 89202 places reachable, nearest -1960 12 148); nearest 48 units |
| 81 | c3a1a | c3a1 | c3a1b | **no** | 1930 | 0 | drop 2, jump 2 | the level change is fired by the map itself: wait; at the edge: func_wall, func_wall, func_pushable, func_pushable; no way to: change level (aim -2880 2078 919; from -2052 1280 536, 28451 of 104390 places reachable, nearest -2996 1984 270); nearest 666 units |
| 82 | c3a1b | c3a1a | c3a2e | **no** | 4688 | 0 | door 22, jump 1 | the level change is fired by the map itself: wait; at the edge: func_button, func_door c3a1transdoor, func_door c3a1transdoor, func_button; no way to: change level (aim 868 -524 -132; from -656 1332 -264, 49805 of 52005 places reachable, nearest 864 -524 -352); nearest 220 units |
| 83 | c3a2e | c3a1b | c3a2 | yes | 5351 | 0 | drop 2, jump 5 |  |
| 84 | c3a2 | c3a2e | c3a2a | **no** | 2847 | 0 | door 10 | at the edge: func_breakable, func_train c3a2lift, func_button, func_door c3a2_ele02; no way to: change level (aim -1008 1152 -250; from 1948 420 128, 33020 of 38145 places reachable, nearest -676 916 0); nearest 478 units |
| 85 | c3a2a | c3a2 | c3a2b | yes | 1048 | 1 | crouch 19, door 5, drop 1, jump 1 |  |
| 86 | c3a2b | c3a2a | c3a2c | **no** | 1218 | 0 | crouch 9, jump 1 | at the edge: func_wall p1_status, func_wall, func_rot_button, func_train reactorwater; no way to: change level (aim -400 640 168; from -1020 4 -512, 4731 of 19043 places reachable, nearest -12 356 -481); nearest 808 units |
| 87 | c3a2c | c3a2b | c3a2d | **no** | 631 | 0 | crouch 1 | at the edge: func_wall, func_door, func_button, func_breakable; no way to: change level (aim 48 -1096 -1768; from 404 772 -2143, 4527 of 60087 places reachable, nearest 44 500 -2158); nearest 1643 units |
| 88 | c3a2d | c3a2c | c4a1 | **no** | 3441 | 0 | climb 1, door 18, drop 1 | at the edge: func_door c3a2d_door3, func_door c3a2d_door3, func_recharge, func_healthcharger; no way to: touch trigger_once c4a1b (aim 1144 268 -236; from -60 -844 -749, 53322 of 56305 places reachable, nearest 1140 60 -256); nearest 209 units |
| 89 | c4a1 | c3a2d | c4a2 | **no** | 733 | 0 | jump 1 | no way to: touch trigger_once  (aim -388 176 -52; from -4 2492 1552, 302820 of 426039 places reachable, nearest 36 1820 1664); nearest 2414 units |
| 90 | c4a2 | c4a1 | c4a2a | yes | 4897 | 0 | door 5 | door web1g opens by itself or a scene: wait |
| 91 | c4a2a | c4a2 | c4a2b | **no** | 4447 | 0 | crouch 15, door 6, drop 1, jump 1 | at the edge: func_wall, func_breakable web1e, func_breakable web1g, func_breakable web2; no way to: change level (aim -1140 1584 -420; from 740 -636 156, 86465 of 125007 places reachable, nearest -1140 1580 -648); nearest 228 units |
| 92 | c4a2b | c4a2a | c4a1a | yes | 2113 | 1 | drop 6 |  |
| 93 | c4a1a | c4a2b | c4a1b | **no** | 1828 | 0 | drop 1 | at the edge: func_wall, func_breakable, func_breakable, func_door sp_1; no way to: change level (aim 1782 -2038 724; from -164 -788 240, 304938 of 333127 places reachable, nearest 1348 -844 173); nearest 1385 units |
| 94 | c4a1b | c4a1a | c4a1c | **no** | 76 | 0 |  | no way to: touch trigger_once c4a1c (aim -759 1508 196; from -636 -2940 80, 196 of 407367 places reachable, nearest -684 -2884 80); nearest 4394 units |
| 95 | c4a1c | c4a1b | c4a1d | **no** | 76 | 0 |  | no way to: change level (aim 200 -2416 -552; from -1052 -428 -304, 196 of 85873 places reachable, nearest -996 -476 -304); nearest 2292 units |
| 96 | c4a1d | c4a1c | c4a1e | yes | 5553 | 0 | crouch 36, drop 2, jump 2, lift 1 |  |
| 97 | c4a1e | c4a1d | c4a1f | **no** | 6328 | 0 | crouch 63, drop 4, jump 4, lift 2 | at the edge: func_platrot dn_3, func_breakable, func_breakable, func_platrot dn_1; no way to: touch trigger_once  (aim 1808 -1368 928; from 1484 -1492 -448, 109527 of 112385 places reachable, nearest 1260 -844 128); nearest 1102 units |
| 98 | c4a1f | c4a1e | c4a3 | **no** | 103 | 0 |  | no way to: change level (aim 2198 -2345 924; from 684 -2588 -368, 280 of 276975 places reachable, nearest 764 -2532 -368); nearest 1939 units |
| 99 | c4a3 | c4a1f | c5a1 | **no** | 0 | 0 |  | no floor in the entry box ([420.0, -392.0, -66.0], [452.0, -360.0, 10.0]) |
| 100 | c1a2d | c1a2 | c1a2 | yes | 93 | 0 | crouch 10 |  |
| 101 | c2a2b2 | c2a2a | c2a2a | yes | 307 | 0 |  |  |
| 102 | c2a2h | c2a2g | c2a2g | yes | 0 | 0 |  | the level change is fired by the map itself: wait |
| 103 | c3a2f | c3a2c | c3a2c | yes | 412 | 0 | climb 1 |  |
| 104 | c5a1 | c4a3 | c4a3 | **no** | 98 | 0 |  | at the edge: func_wall, func_wall, func_wall, func_wall; no way to: change level (aim -2840 3430 -3396; from -3380 3404 -3521, 12389 of 773997 places reachable, nearest -3292 3428 -3521); nearest 469 units |
