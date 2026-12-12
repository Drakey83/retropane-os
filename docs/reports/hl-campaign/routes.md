# Half-Life campaign routes (`cargo xtask hl-route`)

The campaign bot's routes (R737, the roadmap's 7h7; design/hl-campaign-test.md "The campaign bot"), worked out from the owner's own maps: each map's collision hulls and its trigger chains. Generated; the routes themselves stay in `target/hl-route` (worked from Valve's maps).

**61 of 104 visits reach their exit** (96 campaign maps, walked from c0a0 through their own level changes).

**57 of 96 campaign maps have a route** (a visit that reaches its exit). Never entered by the walk: none.

| # | Map | From | To | Reached | Length | Uses | Moves | Notes |
|---|---|---|---|---|---|---|---|---|
| 0 | c0a0 | start | c0a0a | yes | 11403 | 0 |  |  |
| 1 | c0a0a | c0a0 | c0a0b | yes | 11684 | 0 | jump 1 |  |
| 2 | c0a0b | c0a0a | c0a0c | **no** | 0 | 0 |  | at the edge: func_door mountain1, func_door mountain1, func_wall, func_wall; no way to: change level (aim -192 -2366 -1540; from -2392 3208 -661, 59719 of 80527 places reachable, nearest 792 -2200 -2000); nearest 1098 units |
| 3 | c0a0c | c0a0b | c0a0d | **no** | 0 | 0 |  | at the edge: func_door doors2, func_wall, func_door doors2, func_door doors2; no way to: change level (aim 1674 212 1490; from -120 256 1569, 59858 of 70484 places reachable, nearest 1576 208 1306); nearest 208 units |
| 4 | c0a0d | c0a0c | c0a0e | **no** | 0 | 0 |  | at the edge: func_pushable, func_wall, func_trackautochange goingdown, func_wall; no way to: change level (aim -530 -620 76; from 3496 2160 1569, 40376 of 48587 places reachable, nearest -1080 -624 -13); nearest 557 units |
| 5 | c0a0e | c0a0d | c1a0 | **no** | 0 | 0 |  | no floor in the entry box ([-580.0, -640.0, 37.0], [-548.0, -608.0, 113.0]) |
| 6 | c1a0 | c0a0e | c1a0d | yes | 2366 | 0 | door 6 | door doorbars opens by itself or a scene: wait; door doors opens by itself or a scene: wait; door doorbars opens by itself or a scene: wait |
| 7 | c1a0d | c1a0 | c1a0a | yes | 2292 | 2 | door 6 |  |
| 8 | c1a0a | c1a0d | c1a0b | yes | 6392 | 0 | drop 1, jump 4 |  |
| 9 | c1a0b | c1a0a | c1a0e | yes | 1840 | 1 | crouch 1, door 2, drop 2, jump 2 |  |
| 10 | c1a0e | c1a0b | c1a0c | **no** | 0 | 0 |  | at the edge: func_rotating p_1, func_train zap1, func_wall, func_wall; no way to: change level (aim 1668 1074 594; from 1496 -168 -360, 5984 of 19956 places reachable, nearest 1672 808 41); nearest 614 units |
| 11 | c1a0c | c1a0e | c1a1 | **no** | 0 | 0 |  | at the edge: func_wall, func_wall, func_wall, func_wall; no way to: change level (aim 574 984 -64; from 1800 888 392, 4240 of 12432 places reachable, nearest 1160 824 -344); nearest 668 units |
| 12 | c1a1 | c1a0c | c1a1a | yes | 6444 | 1 | break 7, climb 1, crouch 1, door 4 |  |
| 13 | c1a1a | c1a1 | c1a1f | yes | 2441 | 0 |  |  |
| 14 | c1a1f | c1a1a | c1a1b | **no** | 0 | 0 |  | at the edge: func_breakable, func_breakable, func_breakable, func_breakable; no way to: change level (aim 82 -1104 -160; from -1360 320 -240, 11050 of 23069 places reachable, nearest 80 48 -240); nearest 1155 units |
| 15 | c1a1b | c1a1f | c1a1c | yes | 2708 | 1 | door 4, lift 2 |  |
| 16 | c1a1c | c1a1b | c1a1d | yes | 9955 | 0 | door 9, drop 1, jump 10, lift 1 |  |
| 17 | c1a1d | c1a1c | c1a1c | yes | 144 | 0 |  |  |
| 18 | c1a1c | c1a1d | c1a2 | **no** | 0 | 0 |  | at the edge: func_pushable, func_wall, func_wall, func_door_rotating; no way to: change level (aim -1512 1430 -2595; from -1096 1168 -3040, 5656 of 22341 places reachable, nearest -1096 1424 -3040); nearest 609 units |
| 19 | c1a2 | c1a1c | c1a2a | yes | 6018 | 3 | break 9, crouch 67, door 7, drop 3, jump 2 |  |
| 20 | c1a2a | c1a2 | c1a2b | yes | 4640 | 0 | climb 1, jump 1 |  |
| 21 | c1a2b | c1a2a | c1a2c | yes | 4113 | 0 | break 5, drop 1, jump 2 |  |
| 22 | c1a2c | c1a2b | c1a2b | yes | 16 | 0 | crouch 1 |  |
| 23 | c1a2b | c1a2c | c1a3 | **no** | 0 | 0 |  | at the edge: func_button, func_breakable, func_breakable, func_breakable; no way to: change level (aim -386 -1569 1659; from -772 -1656 0, 11386 of 13359 places reachable, nearest -180 -1576 384); nearest 1292 units |
| 24 | c1a3 | c1a2b | c1a4 | yes | 1891 | 2 | break 6, crouch 2, door 9 |  |
| 25 | c1a4 | c1a3 | c1a4k | yes | 20389 | 0 | break 4, climb 2, crouch 17, drop 3, jump 2 |  |
| 26 | c1a4k | c1a4 | c1a4b | **no** | 0 | 0 |  | at the edge: func_wall, func_wall, func_wall, func_wall; no way to: change level (aim -2664 -911 -1662; from -2040 -1935 -3152, 17653 of 19992 places reachable, nearest -2808 -1535 -3152); nearest 1622 units |
| 27 | c1a4b | c1a4k | c1a4d | **no** | 0 | 0 |  | no way to: change level (aim -2649 -786 -1022; from -633 -3556 -1302, 169 of 26120 places reachable, nearest -729 -3460 -1302); nearest 3304 units |
| 28 | c1a4d | c1a4b | c1a4e | yes | 6413 | 0 | climb 1, drop 1, jump 2 |  |
| 29 | c1a4e | c1a4d | c1a4d | yes | 192 | 0 |  |  |
| 30 | c1a4d | c1a4e | c1a4b | yes | 6941 | 0 | break 6, climb 2, crouch 13, drop 3, jump 2 |  |
| 31 | c1a4b | c1a4d | c1a4f | **no** | 0 | 0 |  | at the edge: func_wall, func_door c1a4bdoor3, func_wall, func_wall; no way to: change level (aim 6 813 -1243; from -2697 -868 -1074, 18249 of 26120 places reachable, nearest -265 44 -2418); nearest 1430 units |
| 32 | c1a4f | c1a4b | c1a4b | yes | 144 | 0 |  |  |
| 33 | c1a4b | c1a4f | c1a4i | **no** | 0 | 0 |  | at the edge: func_wall, func_rot_button, func_door c1a4bdoor5, func_wall; no way to: change level (aim -58 -1100 -951; from -185 860 -1126, 18178 of 26120 places reachable, nearest -377 -596 -1382); nearest 736 units |
| 34 | c1a4i | c1a4b | c1a4g | yes | 1923 | 0 | climb 2, drop 2, jump 1 |  |
| 35 | c1a4g | c1a4i | c1a4j | **no** | 0 | 0 |  | at the edge: func_wall, func_wall, momentary_rot_button, func_pushable; no way to: change level (aim 2812 -1406 -2548; from -584 -1292 -270, 17702 of 23474 places reachable, nearest 1528 -1324 -2528); nearest 1287 units |
| 36 | c1a4j | c1a4g | c2a1 | yes | 3360 | 0 | drop 4, jump 2 |  |
| 37 | c2a1 | c1a4j | c2a1b | yes | 5629 | 0 | drop 1 |  |
| 38 | c2a1b | c2a1 | c2a1a | yes | 3692 | 1 | climb 2, door 3 |  |
| 39 | c2a1a | c2a1b | c2a1b | yes | 374 | 0 |  |  |
| 40 | c2a1b | c2a1a | c2a1 | yes | 4044 | 2 | door 2, drop 1, jump 1 |  |
| 41 | c2a1 | c2a1b | c2a2 | yes | 8834 | 0 | break 3, climb 1, door 5, drop 1, jump 1 |  |
| 42 | c2a2 | c2a1 | c2a2a | yes | 4282 | 0 | drop 1 |  |
| 43 | c2a2a | c2a2 | c2a2b1 | yes | 6516 | 0 | drop 1, jump 1, lift 1 |  |
| 44 | c2a2b1 | c2a2a | c2a2c | yes | 5677 | 0 | climb 1, drop 1, jump 2, lift 1 |  |
| 45 | c2a2c | c2a2b1 | c2a2d | yes | 3052 | 0 |  |  |
| 46 | c2a2d | c2a2c | c2a2e | yes | 7895 | 2 | door 7, drop 2, lift 1 |  |
| 47 | c2a2e | c2a2d | c2a2f | **no** | 0 | 0 |  | at the edge: func_breakable, func_breakable, func_wall, func_trackchange trainlift2; no way to: change level (aim -524 -2836 560; from -56 2288 -644, 24952 of 35974 places reachable, nearest -776 -1936 -628); nearest 1512 units |
| 48 | c2a2f | c2a2e | c2a2g | **no** | 0 | 0 |  | at the edge: func_ladder, func_rot_button timetrack1switch, func_train flood1a, func_wall; no way to: change level (aim 464 540 -100; from -3000 -1888 -208, 16285 of 20839 places reachable, nearest 456 544 -348); nearest 248 units |
| 49 | c2a2g | c2a2f | c2a3 | yes | 6838 | 0 | door 4, drop 4, jump 3 | door tblast2 opens by itself or a scene: wait |
| 50 | c2a3 | c2a2g | c2a3a | yes | 8738 | 0 | door 10, drop 6, jump 5, lift 1 |  |
| 51 | c2a3a | c2a3 | c2a3b | yes | 7638 | 1 | crouch 14, door 3, drop 1, jump 2 |  |
| 52 | c2a3b | c2a3a | c2a3c | **no** | 0 | 0 |  | at the edge: func_wall, func_pushable, func_wall, func_train generator; no way to: change level (aim -640 2152 1176; from 1500 1620 912, 13695 of 20592 places reachable, nearest -372 2132 824); nearest 443 units |
| 53 | c2a3c | c2a3b | c2a3d | yes | 4696 | 1 | door 3, drop 1, jump 2 |  |
| 54 | c2a3d | c2a3c | c2a3e | yes | 6343 | 1 | jump 1, lift 1 |  |
| 55 | c2a3e | c2a3d | c2a4 | **no** | 0 | 0 |  | at the edge: func_wall; no way to: change level (aim -2655 128 191; from 1716 -2552 2488, 11094 of 20084 places reachable, nearest 1620 -648 2488); nearest 4915 units |
| 56 | c2a4 | c2a3e | c2a4a | yes | 5277 | 0 | crouch 31, jump 5, lift 2 |  |
| 57 | c2a4a | c2a4 | c2a4b | yes | 4849 | 0 | crouch 39, drop 1, jump 1 |  |
| 58 | c2a4b | c2a4a | c2a4c | **no** | 0 | 0 |  | at the edge: func_conveyor rightconv, func_rot_button, func_conveyor middleconv, func_rot_button; no way to: change level (aim -424 -2624 -392; from 728 -40 -188, 13517 of 18502 places reachable, nearest -616 -1704 -944); nearest 1090 units |
| 59 | c2a4c | c2a4b | c2a4d | **no** | 0 | 0 |  | at the edge: func_wall, func_ladder, func_conveyor, func_conveyor; no way to: change level (aim -48 -2776 -1328; from -1672 -824 -448, 2674 of 29838 places reachable, nearest -552 -1048 -832); nearest 1867 units |
| 60 | c2a4d | c2a4c | c2a4e | yes | 6458 | 2 | climb 1, door 5, jump 3 |  |
| 61 | c2a4e | c2a4d | c2a4f | yes | 9598 | 0 | jump 4 | the level change is fired by the map itself: wait |
| 62 | c2a4f | c2a4e | c2a4e | yes | 311 | 0 |  |  |
| 63 | c2a4e | c2a4f | c2a4g | yes | 3702 | 3 | door 19 |  |
| 64 | c2a4g | c2a4e | c2a5 | yes | 2203 | 0 | break 6 |  |
| 65 | c2a5 | c2a4g | c2a5w | yes | 7965 | 0 | drop 17, jump 6 |  |
| 66 | c2a5w | c2a5 | c2a5x | yes | 6275 | 0 | climb 2, crouch 4, drop 1 |  |
| 67 | c2a5x | c2a5w | c2a5a | yes | 5502 | 0 | break 4, climb 1, crouch 5, drop 1, jump 1 |  |
| 68 | c2a5a | c2a5x | c2a5b | **no** | 0 | 0 |  | at the edge: func_wall, func_breakable, func_wall, func_door xxx; no way to: change level (aim -1068 824 840; from 1064 472 800, 125678 of 126947 places reachable, nearest -1352 824 817); nearest 285 units |
| 69 | c2a5b | c2a5a | c2a5c | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim -2056 2432 64; from 184 1096 -118, 72 of 28115 places reachable, nearest -8 1112 -117); nearest 2443 units |
| 70 | c2a5c | c2a5b | c2a5d | yes | 6057 | 0 | crouch 22, drop 2, jump 7 |  |
| 71 | c2a5d | c2a5c | c2a5e | yes | 3988 | 0 | crouch 1, door 3, drop 1, lift 1 |  |
| 72 | c2a5e | c2a5d | c2a5f | yes | 12216 | 2 | break 4, door 10, jump 2 |  |
| 73 | c2a5f | c2a5e | c2a5g | **no** | 0 | 0 |  | at the edge: func_wall, func_wall, func_door pod_pop_1, func_wall; no way to: change level (aim -761 366 -1762; from 520 2668 -1696, 6804 of 46517 places reachable, nearest -616 700 -1536); nearest 429 units |
| 74 | c2a5g | c2a5f | c3a1 | **no** | 0 | 0 |  | at the edge: func_wall_toggle powerbox_shards, func_door_rotating powerbox_shards, func_wall_toggle powerbox_shards, func_breakable; no way to: change level (aim 2574 2360 -1812; from 998 -2498 -1808, 28927 of 46103 places reachable, nearest 1766 2350 -1828); nearest 808 units |
| 75 | c3a1 | c2a5g | c3a1a | yes | 5624 | 0 | climb 1, jump 2 |  |
| 76 | c3a1a | c3a1 | c3a1b | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; at the edge: func_wall, func_wall, func_pushable, func_pushable; no way to: change level (aim -2880 2078 919; from -2136 1148 344, 6111 of 25897 places reachable, nearest -3000 1980 264); nearest 673 units |
| 77 | c3a1b | c3a1a | c3a2e | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; at the edge: func_button, func_door c3a1transdoor, func_door c3a1transdoor, func_button; no way to: change level (aim 868 -524 -132; from -660 1328 -264, 11960 of 12667 places reachable, nearest 860 -528 -352); nearest 220 units |
| 78 | c3a2e | c3a1b | c3a2 | yes | 5369 | 0 | drop 2, jump 5 |  |
| 79 | c3a2 | c3a2e | c3a2a | **no** | 0 | 0 |  | at the edge: func_breakable, func_train c3a2lift, func_button, func_door c3a2_ele02; no way to: change level (aim -1008 1152 -250; from 1944 520 128, 8180 of 9335 places reachable, nearest -680 904 0); nearest 481 units |
| 80 | c3a2a | c3a2 | c3a2b | yes | 1301 | 0 | drop 3, jump 1 |  |
| 81 | c3a2b | c3a2a | c3a2c | **no** | 0 | 0 |  | at the edge: func_wall p1_status, func_wall, func_rot_button, func_train reactorwater; no way to: change level (aim -400 640 168; from -912 -40 -512, 1176 of 4734 places reachable, nearest 0 360 -488); nearest 818 units |
| 82 | c3a2c | c3a2b | c3a2d | **no** | 0 | 0 |  | at the edge: func_wall, func_door, func_button, func_breakable; no way to: change level (aim 48 -1096 -1768; from 472 824 -2176, 1127 of 15044 places reachable, nearest 40 504 -2176); nearest 1651 units |
| 83 | c3a2d | c3a2c | c4a1 | **no** | 0 | 0 |  | at the edge: func_door c3a2d_door3, func_door c3a2d_door3, func_recharge, func_healthcharger; no way to: touch trigger_once c4a1b (aim 1144 268 -236; from -24 -840 -768, 13310 of 14069 places reachable, nearest 1144 56 -256); nearest 213 units |
| 84 | c4a1 | c3a2d | c4a2 | **no** | 0 | 0 |  | no way to: touch trigger_once  (aim -388 176 -52; from -8 2488 1552, 144 of 106492 places reachable, nearest -88 2408 1552); nearest 2765 units |
| 85 | c4a2 | c4a1 | c4a2a | yes | 4865 | 0 | drop 1, jump 1 |  |
| 86 | c4a2a | c4a2 | c4a2b | **no** | 0 | 0 |  | at the edge: func_wall, func_breakable web1e, func_breakable web1g, func_breakable web2; no way to: change level (aim -1140 1584 -420; from 952 -664 94, 21454 of 31208 places reachable, nearest -1144 1576 -648); nearest 228 units |
| 87 | c4a2b | c4a2a | c4a1a | yes | 2046 | 1 | door 1, drop 5, jump 2 |  |
| 88 | c4a1a | c4a2b | c4a1b | **no** | 0 | 0 |  | at the edge: func_wall, func_breakable, func_breakable, func_door sp_1; no way to: change level (aim 1782 -2038 724; from -168 -792 0, 76037 of 83097 places reachable, nearest 1352 -840 174); nearest 1387 units |
| 89 | c4a1b | c4a1a | c4a1c | **no** | 0 | 0 |  | no way to: touch trigger_once c4a1c (aim -759 1508 196; from -632 -2936 80, 49 of 101809 places reachable, nearest -680 -2888 80); nearest 4398 units |
| 90 | c4a1c | c4a1b | c4a1d | **no** | 0 | 0 |  | no way to: change level (aim 200 -2416 -552; from -1048 -424 -304, 49 of 21395 places reachable, nearest -1000 -472 -304); nearest 2298 units |
| 91 | c4a1d | c4a1c | c4a1e | yes | 5503 | 0 | crouch 18, drop 1, jump 2, lift 1 |  |
| 92 | c4a1e | c4a1d | c4a1f | **no** | 0 | 0 |  | no way to: touch trigger_once  (aim 1808 -1368 928; from 1112 -1480 -448, 355 of 27570 places reachable, nearest 1608 -1432 -448); nearest 1392 units |
| 93 | c4a1f | c4a1e | c4a3 | **no** | 0 | 0 |  | no way to: change level (aim 2198 -2345 924; from 680 -2584 -368, 70 of 69257 places reachable, nearest 760 -2536 -368); nearest 1943 units |
| 94 | c4a3 | c4a1f | c5a1 | **no** | 0 | 0 |  | no way to: change level (aim 1230 1822 3796; from 3048 -1648 -744, 340 of 138196 places reachable, nearest 2888 -1536 -744); nearest 5885 units |
| 95 | c1a2d | c1a2 | c1a2 | **no** | 0 | 0 |  | at the edge: func_pushable, func_pushable, func_pushable, func_wall; no way to: change level (aim 1472 -1423 -512; from 1318 -1590 -511, 2400 of 3502 places reachable, nearest 1366 -1398 -576); nearest 126 units |
| 96 | c1a3a | c1a3b | c1a3d | yes | 7206 | 2 | door 7, drop 1, jump 2, lift 2 |  |
| 97 | c1a3b | c1a3a | c1a3c | **no** | 0 | 0 |  | at the edge: func_ladder, func_wall, func_wall, func_breakable; no way to: change level (aim -928 -1580 368; from 184 -904 640, 233782 of 238931 places reachable, nearest -936 -1576 576); nearest 208 units |
| 98 | c1a3c | c1a3b | c1a3 | yes | 1837 | 1 | door 3, drop 1, jump 1 |  |
| 99 | c1a3d | c1a3a | c1a3 | yes | 2729 | 1 | door 4, drop 1, jump 4 |  |
| 100 | c2a2b2 | c2a2a | c2a2a | yes | 151 | 0 |  |  |
| 101 | c2a2h | c2a2g | c2a2g | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; at the edge: func_button, func_door blast2, func_door blast2, func_button; no way to: change level (aim -54 -416 -620; from -40 -420 -784, 12225 of 14177 places reachable, nearest -56 -420 -784); nearest 164 units |
| 102 | c3a2f | c3a2c | c3a2c | **no** | 0 | 0 |  | at the edge: func_rotating, func_breakable, func_wall, func_ladder; no way to: change level (aim 416 656 -1748; from -248 -1064 -1792, 1737 of 5879 places reachable, nearest 104 -536 -1792); nearest 1233 units |
| 103 | c5a1 | c4a3 | c4a3 | **no** | 0 | 0 |  | no way to: change level (aim -2840 3430 -3396; from -2840 3392 -3480, 4 of 193917 places reachable, nearest -2840 3408 -3480); nearest 87 units |
