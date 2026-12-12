# Half-Life campaign routes (`cargo xtask hl-route`)

The campaign bot's routes (R737, the roadmap's 7h7; design/hl-campaign-test.md "The campaign bot"), worked out from the owner's own maps: each map's collision hulls and its trigger chains. Generated; the routes themselves stay in `target/hl-route` (worked from Valve's maps).

**67 of 170 visits reach their exit** (96 campaign maps, walked from c0a0 through their own level changes).

| # | Map | From | To | Reached | Length | Uses | Moves | Notes |
|---|---|---|---|---|---|---|---|---|
| 0 | c0a0 | start | c0a0a | yes | 11403 | 0 |  |  |
| 1 | c0a0a | c0a0 | c0a0b | yes | 11647 | 0 | drop 2 |  |
| 2 | c0a0b | c0a0a | c0a0c | **no** | 0 | 0 |  | no way to: change level (aim -192 -2366 -1540; from -2392 3208 -661, 59634 of 80527 places reachable, nearest 792 -2200 -2000); nearest 1098 units |
| 3 | c0a0c | c0a0b | c0a0d | **no** | 0 | 0 |  | no way to: change level (aim 1674 212 1490; from -120 256 1569, 43735 of 70484 places reachable, nearest 1672 480 592); nearest 937 units |
| 4 | c0a0d | c0a0c | c0a0e | **no** | 0 | 0 |  | no way to: change level (aim -530 -620 76; from 3496 2160 1569, 21043 of 48587 places reachable, nearest 568 368 -691); nearest 1664 units |
| 5 | c0a0e | c0a0d | c1a0 | **no** | 0 | 0 |  | no floor in the entry box ([-580.0, -640.0, 37.0], [-548.0, -608.0, 113.0]) |
| 6 | c1a0 | c0a0e | c1a0d | yes | 2366 | 0 | door 6 | door doorbars opens by itself or a scene: wait; door doors opens by itself or a scene: wait; door doorbars opens by itself or a scene: wait |
| 7 | c1a0d | c1a0 | c1a0a | yes | 2292 | 2 | door 6 |  |
| 8 | c1a0a | c1a0d | c1a0b | yes | 6222 | 6 | door 18, drop 2 |  |
| 9 | c1a0b | c1a0a | c1a0c | **no** | 0 | 0 |  | no way to: change level (aim 1668 1074 594; from 704 984 -144, 2016 of 9641 places reachable, nearest 1104 680 -104); nearest 980 units |
| 10 | c1a0c | c1a0b | c1a0e | **no** | 0 | 0 |  | no way to: change level (aim 1668 1074 594; from -2104 888 -1584, 2508 of 12428 places reachable, nearest -1768 1080 -1584); nearest 4068 units |
| 11 | c1a0e | c1a0c | c1a0c | **no** | 0 | 0 |  | no way to: change level (aim 1668 1074 594; from 1800 888 392, 5934 of 19956 places reachable, nearest 1800 888 392); nearest 305 units |
| 12 | c1a0c | c1a0e | c1a1 | **no** | 0 | 0 |  | no way to: change level (aim 574 984 -64; from 1800 888 392, 3961 of 12428 places reachable, nearest 1160 824 -344); nearest 668 units |
| 13 | c1a1 | c1a0c | c1a1a | yes | 6444 | 1 | break 7, climb 1, crouch 1, door 4 |  |
| 14 | c1a1a | c1a1 | c1a1f | yes | 2441 | 0 |  |  |
| 15 | c1a1f | c1a1a | c1a1b | **no** | 0 | 0 |  | no way to: change level (aim 82 -1104 -160; from -1360 320 -240, 11049 of 23069 places reachable, nearest 80 48 -240); nearest 1155 units |
| 16 | c1a1b | c1a1f | c1a1c | **no** | 0 | 0 |  | no way to: change level (aim 1900 -1124 -168; from -292 -168 -204, 7087 of 8916 places reachable, nearest 1820 -1112 -378); nearest 225 units |
| 17 | c1a1c | c1a1b | c1a1d | **no** | 0 | 0 |  | no way to: change level (aim -887 1413 -2664; from -88 -3168 -256, 9847 of 22341 places reachable, nearest -824 -144 -3312); nearest 1688 units |
| 18 | c1a1d | c1a1c | c1a1c | yes | 144 | 0 |  |  |
| 19 | c1a1c | c1a1d | c1a2 | **no** | 0 | 0 |  | no way to: change level (aim -1512 1430 -2595; from -1096 1168 -3040, 5656 of 22341 places reachable, nearest -1096 1424 -3040); nearest 609 units |
| 20 | c1a2 | c1a1c | c1a2a | yes | 6018 | 3 | break 9, crouch 67, door 7, drop 3, jump 2 |  |
| 21 | c1a2a | c1a2 | c1a2b | yes | 4640 | 0 | climb 1, jump 1 |  |
| 22 | c1a2b | c1a2a | c1a2c | yes | 3946 | 1 | break 5, door 4, drop 1, jump 1 |  |
| 23 | c1a2c | c1a2b | c1a2b | yes | 16 | 0 | crouch 1 |  |
| 24 | c1a2b | c1a2c | c1a3 | **no** | 0 | 0 |  | no way to: change level (aim -386 -1569 1659; from -772 -1656 0, 11363 of 13359 places reachable, nearest -180 -1576 384); nearest 1292 units |
| 25 | c1a3 | c1a2b | c1a4 | yes | 1891 | 2 | break 6, crouch 2, door 9 |  |
| 26 | c1a4 | c1a3 | c1a4k | yes | 20367 | 0 | break 7, climb 2, crouch 17, drop 4 |  |
| 27 | c1a4k | c1a4 | c1a4b | **no** | 0 | 0 |  | no way to: change level (aim -2664 -911 -1662; from -2040 -1935 -3152, 2800 of 19992 places reachable, nearest -2120 -1871 -3136); nearest 1841 units |
| 28 | c1a4b | c1a4k | c1a4d | **no** | 0 | 0 |  | no way to: change level (aim -2649 -786 -1022; from -633 -3556 -1302, 169 of 26120 places reachable, nearest -729 -3460 -1302); nearest 3304 units |
| 29 | c1a4d | c1a4b | c1a4e | yes | 6511 | 0 | climb 1, drop 2, jump 2 |  |
| 30 | c1a4e | c1a4d | c1a4d | yes | 192 | 0 |  |  |
| 31 | c1a4d | c1a4e | c1a4b | yes | 3073 | 1 | break 6, climb 1, crouch 15, door 3, drop 2 |  |
| 32 | c1a4b | c1a4d | c1a4f | **no** | 0 | 0 |  | no way to: change level (aim 6 813 -1243; from -2697 -868 -1074, 18249 of 26120 places reachable, nearest -265 44 -2418); nearest 1430 units |
| 33 | c1a4f | c1a4b | c1a4b | yes | 144 | 0 |  |  |
| 34 | c1a4b | c1a4f | c1a4i | **no** | 0 | 0 |  | no way to: change level (aim -58 -1100 -951; from -185 860 -1126, 18178 of 26120 places reachable, nearest -377 -596 -1382); nearest 736 units |
| 35 | c1a4i | c1a4b | c1a4g | yes | 2086 | 0 | climb 2, drop 4 |  |
| 36 | c1a4g | c1a4i | c1a4j | **no** | 0 | 0 |  | no way to: change level (aim 2812 -1406 -2548; from -584 -1292 -270, 3606 of 23474 places reachable, nearest -312 -1356 -2462); nearest 3126 units |
| 37 | c1a4j | c1a4g | c2a1 | yes | 3578 | 0 | drop 3 |  |
| 38 | c2a1 | c1a4j | c2a1b | yes | 6772 | 0 | drop 1 |  |
| 39 | c2a1b | c2a1 | c2a1a | yes | 3692 | 1 | climb 2, door 3 |  |
| 40 | c2a1a | c2a1b | c2a1b | yes | 374 | 0 |  |  |
| 41 | c2a1b | c2a1a | c2a1 | yes | 4274 | 2 | door 2, drop 2 |  |
| 42 | c2a1 | c2a1b | c2a2 | yes | 8899 | 0 | break 3, climb 1, door 5, drop 1, jump 1 |  |
| 43 | c2a2 | c2a1 | c2a2a | yes | 4282 | 0 | drop 1 |  |
| 44 | c2a2a | c2a2 | c2a2b1 | yes | 7733 | 0 | drop 5, jump 2 |  |
| 45 | c2a2b1 | c2a2a | c2a2c | **no** | 0 | 0 |  | no way to: change level (aim -1736 -2670 1294; from -3416 272 108, 3128 of 19316 places reachable, nearest -3336 -816 364); nearest 2620 units |
| 46 | c2a2c | c2a2b1 | c2a2d | yes | 3052 | 0 |  |  |
| 47 | c2a2d | c2a2c | c2a2e | yes | 8270 | 2 | door 7, drop 2 |  |
| 48 | c2a2e | c2a2d | c2a2f | **no** | 0 | 0 |  | no way to: change level (aim -524 -2836 560; from -56 2288 -644, 24952 of 35974 places reachable, nearest -776 -1936 -628); nearest 1512 units |
| 49 | c2a2f | c2a2e | c2a2g | **no** | 0 | 0 |  | no way to: change level (aim 464 540 -100; from -3000 -1888 -208, 16282 of 20839 places reachable, nearest 456 544 -348); nearest 248 units |
| 50 | c2a2g | c2a2f | c2a3 | yes | 6861 | 0 | door 4, drop 5, jump 2 | door tblast2 opens by itself or a scene: wait |
| 51 | c2a3 | c2a2g | c2a3a | yes | 5633 | 0 | break 3, drop 4 |  |
| 52 | c2a3a | c2a3 | c2a3b | yes | 7677 | 1 | crouch 14, door 3, drop 2, jump 1 |  |
| 53 | c2a3b | c2a3a | c2a3c | **no** | 0 | 0 |  | no way to: change level (aim -640 2152 1176; from 1500 1620 912, 5610 of 20592 places reachable, nearest 1356 1860 848); nearest 2044 units |
| 54 | c2a3c | c2a3b | c2a3d | yes | 4726 | 1 | break 3, door 3, drop 2 |  |
| 55 | c2a3d | c2a3c | c2a3e | **no** | 0 | 0 |  | no way to: touch trigger_once  (aim -2000 -600 852; from 1808 360 168, 3297 of 20908 places reachable, nearest 1168 -1192 180); nearest 3292 units |
| 56 | c2a3e | c2a3d | c2a4 | **no** | 0 | 0 |  | no way to: change level (aim -2655 128 191; from 1716 -2552 2488, 11094 of 20075 places reachable, nearest 1620 -648 2488); nearest 4915 units |
| 57 | c2a4 | c2a3e | c2a4a | **no** | 0 | 0 |  | no way to: change level (aim -182 736 138; from -2008 120 136, 11961 of 22887 places reachable, nearest -216 536 84); nearest 210 units |
| 58 | c2a4a | c2a4 | c2a4b | yes | 5972 | 1 | climb 1, crouch 47, door 4, drop 2 |  |
| 59 | c2a4b | c2a4a | c2a4c | **no** | 0 | 0 |  | no way to: change level (aim -424 -2624 -392; from 728 -40 -188, 3064 of 18502 places reachable, nearest 104 -280 -320); nearest 2404 units |
| 60 | c2a4c | c2a4b | c2a4d | **no** | 0 | 0 |  | no way to: change level (aim -48 -2776 -1328; from -1672 -824 -448, 2536 of 29838 places reachable, nearest -552 -1048 -832); nearest 1867 units |
| 61 | c2a4d | c2a4c | c2a4e | yes | 6238 | 3 | climb 1, door 14 | door doubledoors opens by itself or a scene: wait |
| 62 | c2a4e | c2a4d | c2a4f | yes | 4504 | 2 | door 4 | the level change is fired by the map itself: wait |
| 63 | c2a4f | c2a4e | c2a4e | yes | 311 | 0 |  |  |
| 64 | c2a4e | c2a4f | c2a4g | yes | 3702 | 3 | door 19 |  |
| 65 | c2a4g | c2a4e | c2a5 | yes | 2203 | 0 | break 6 |  |
| 66 | c2a5 | c2a4g | c2a5w | yes | 7861 | 1 | door 5, drop 29, jump 1 |  |
| 67 | c2a5w | c2a5 | c2a5x | yes | 6275 | 0 | climb 2, crouch 4, drop 1 |  |
| 68 | c2a5x | c2a5w | c2a5a | **no** | 0 | 0 |  | no way to: change level (aim 2448 -796 528; from -1192 -680 896, 119213 of 124220 places reachable, nearest 1832 -792 896); nearest 718 units |
| 69 | c2a5a | c2a5x | c2a5b | **no** | 0 | 0 |  | no way to: change level (aim -1068 824 840; from 1064 472 800, 125574 of 126935 places reachable, nearest -1352 824 817); nearest 285 units |
| 70 | c2a5b | c2a5a | c2a5c | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim -2056 2432 64; from 184 1096 -118, 72 of 28115 places reachable, nearest -8 1112 -117); nearest 2443 units |
| 71 | c2a5c | c2a5b | c2a5d | **no** | 0 | 0 |  | no way to: change level (aim -116 -680 -180; from 1144 -40 -352, 16933 of 155759 places reachable, nearest -120 -680 -96); nearest 84 units |
| 72 | c2a5d | c2a5c | c2a5e | yes | 4469 | 0 | crouch 1, door 3, drop 2, jump 1 |  |
| 73 | c2a5e | c2a5d | c2a5f | yes | 10897 | 2 | break 8, door 4 |  |
| 74 | c2a5f | c2a5e | c2a5g | **no** | 0 | 0 |  | no way to: change level (aim -761 366 -1762; from 520 2668 -1696, 6804 of 46517 places reachable, nearest -616 700 -1536); nearest 429 units |
| 75 | c2a5g | c2a5f | c3a1 | **no** | 0 | 0 |  | no way to: change level (aim 2574 2360 -1812; from 998 -2498 -1808, 28927 of 46103 places reachable, nearest 1766 2350 -1828); nearest 808 units |
| 76 | c3a1 | c2a5g | c3a1a | yes | 5640 | 0 | climb 1, drop 1, jump 1 |  |
| 77 | c3a1a | c3a1 | c3a1b | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim -2880 2078 919; from -2136 1148 344, 6111 of 25897 places reachable, nearest -3000 1980 264); nearest 673 units |
| 78 | c3a1b | c3a1a | c3a2e | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim 868 -524 -132; from -660 1328 -264, 11959 of 12667 places reachable, nearest 860 -528 -352); nearest 220 units |
| 79 | c3a2e | c3a1b | c3a2 | yes | 11289 | 0 | break 16, climb 1, door 8, drop 70, jump 1 |  |
| 80 | c3a2 | c3a2e | c3a2a | **no** | 0 | 0 |  | no way to: change level (aim -1008 1152 -250; from 1944 520 128, 5947 of 9335 places reachable, nearest -680 904 0); nearest 481 units |
| 81 | c3a2a | c3a2 | c3a2b | **no** | 0 | 0 |  | no way to: change level (aim -1020 2 -464; from -1512 -472 160, 18714 of 23176 places reachable, nearest -1032 40 -430); nearest 52 units |
| 82 | c3a2b | c3a2a | c3a2c | **no** | 0 | 0 |  | no way to: change level (aim -400 640 168; from -912 -40 -512, 1176 of 4734 places reachable, nearest 0 360 -488); nearest 818 units |
| 83 | c3a2c | c3a2b | c3a2d | **no** | 0 | 0 |  | no way to: change level (aim 48 -1096 -1768; from 472 824 -2176, 1127 of 15044 places reachable, nearest 40 504 -2176); nearest 1651 units |
| 84 | c3a2d | c3a2c | c4a1 | **no** | 0 | 0 |  | no way to: touch trigger_once c4a1b (aim 1144 268 -236; from -24 -840 -768, 13310 of 14069 places reachable, nearest 1144 56 -256); nearest 213 units |
| 85 | c4a1 | c3a2d | c4a2 | **no** | 0 | 0 |  | no way to: touch trigger_once  (aim -388 176 -52; from -8 2488 1552, 144 of 106492 places reachable, nearest -88 2408 1552); nearest 2765 units |
| 86 | c4a2 | c4a1 | c4a2a | yes | 4843 | 0 | break 3 |  |
| 87 | c4a2a | c4a2 | c4a2b | **no** | 0 | 0 |  | no way to: change level (aim -1140 1584 -420; from 952 -664 94, 16336 of 31182 places reachable, nearest -1144 1576 -648); nearest 228 units |
| 88 | c4a2b | c4a2a | c4a1a | yes | 2030 | 1 | drop 7 |  |
| 89 | c4a1a | c4a2b | c4a1b | **no** | 0 | 0 |  | no way to: change level (aim 1782 -2038 724; from -168 -792 0, 75750 of 83097 places reachable, nearest 1352 -840 174); nearest 1387 units |
| 90 | c4a1b | c4a1a | c4a1c | **no** | 0 | 0 |  | no way to: touch trigger_once c4a1c (aim -759 1508 196; from -632 -2936 80, 49 of 101809 places reachable, nearest -680 -2888 80); nearest 4398 units |
| 91 | c4a1c | c4a1b | c4a1d | **no** | 0 | 0 |  | no way to: change level (aim 200 -2416 -552; from -1048 -424 -304, 49 of 21395 places reachable, nearest -1000 -472 -304); nearest 2298 units |
| 92 | c4a1d | c4a1c | c4a1e | **no** | 0 | 0 |  | no way to: change level (aim 1052 -1216 -396; from 136 -2472 -448, 7712 of 21185 places reachable, nearest 744 -1832 -992); nearest 911 units |
| 93 | c4a1e | c4a1d | c4a1f | **no** | 0 | 0 |  | no way to: touch trigger_once  (aim 1808 -1368 928; from 1112 -1480 -448, 355 of 27570 places reachable, nearest 1608 -1432 -448); nearest 1392 units |
| 94 | c4a1f | c4a1e | c4a3 | **no** | 0 | 0 |  | no way to: change level (aim 2198 -2345 924; from 680 -2584 -368, 70 of 69257 places reachable, nearest 760 -2536 -368); nearest 1943 units |
| 95 | c4a3 | c4a1f | c5a1 | **no** | 0 | 0 |  | no way to: change level (aim 1230 1822 3796; from 3048 -1648 -744, 340 of 138196 places reachable, nearest 2888 -1536 -744); nearest 5885 units |
| 96 | c5a1 | c4a3 | c4a3 | **no** | 0 | 0 |  | no way to: change level (aim -2840 3430 -3396; from -2840 3392 -3480, 4 of 193917 places reachable, nearest -2840 3408 -3480); nearest 87 units |
| 97 | c4a3 | c5a1 | c4a1f | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim 3208 -1514 -570; from 1208 1792 3711, 4 of 138196 places reachable, nearest 1208 1776 3711); nearest 5757 units |
| 98 | c4a1f | c4a3 | c4a1e | **no** | 0 | 0 |  | no way to: change level (aim -800 1520 432; from 1800 -1480 400, 62005 of 69257 places reachable, nearest -808 1512 -2752); nearest 3184 units |
| 99 | c4a1e | c4a1f | c4a1d | **no** | 0 | 0 |  | no floor in the entry box ([304.0, 2720.0, 1696.0], [336.0, 2752.0, 1760.0]) |
| 100 | c4a1d | c4a1e | c4a1c | **no** | 0 | 0 |  | no way to: change level (aim 132 -1868 52; from 728 -1384 -448, 12967 of 21185 places reachable, nearest 152 -1880 -448); nearest 501 units |
| 101 | c4a1c | c4a1d | c4a1b | **no** | 0 | 0 |  | no way to: change level (aim -1066 -1466 -348; from 136 -2472 -448, 16774 of 21395 places reachable, nearest -1000 -1544 -416); nearest 123 units |
| 102 | c4a1b | c4a1c | c4a1a | **no** | 0 | 0 |  | no way to: change level (aim -344 -3416 176; from -776 1496 268, 31508 of 101809 places reachable, nearest -1448 -808 -1472); nearest 3277 units |
| 103 | c4a1a | c4a1b | c4a2b | **no** | 0 | 0 |  | no way to: change level (aim -1476 -1844 3156; from -984 -1288 557, 55239 of 83097 places reachable, nearest -1032 -1320 557); nearest 2688 units |
| 104 | c4a2b | c4a1a | c4a2a | **no** | 0 | 0 |  | no way to: change level (aim 12 -420 764; from 120 640 -636, 507 of 5368 places reachable, nearest 40 448 -508); nearest 1540 units |
| 105 | c4a2a | c4a2b | c4a2 | **no** | 0 | 0 |  | no way to: change level (aim 2852 -1464 264; from -1240 1736 -202, 963 of 31182 places reachable, nearest -984 1496 -648); nearest 4930 units |
| 106 | c4a2 | c4a2a | c4a1 | **no** | 0 | 0 |  | no way to: change level (aim 2808 40 1700; from -1504 784 -192, 85137 of 90244 places reachable, nearest 2896 -144 16); nearest 1696 units |
| 107 | c4a1 | c4a2 | c3a2d | **no** | 0 | 0 |  | no way to: change level (aim -2212 -1916 -68; from -264 200 1520, 97844 of 106492 places reachable, nearest -968 -680 127); nearest 1764 units |
| 108 | c3a2d | c4a1 | c3a2c | **no** | 0 | 0 |  | no way to: change level (aim 0 -696 -708; from 1144 264 -256, 4 of 14069 places reachable, nearest 1128 264 -256); nearest 1549 units |
| 109 | c3a2c | c3a2d | c3a2f | **no** | 0 | 0 |  | no way to: change level (aim 1488 -1056 -1364; from 40 -696 -768, 619 of 15044 places reachable, nearest 408 -456 -768); nearest 1372 units |
| 110 | c3a2f | c3a2c | c3a2c | **no** | 0 | 0 |  | no way to: change level (aim 416 656 -1748; from -248 -1064 -1792, 1737 of 5879 places reachable, nearest 104 -536 -1792); nearest 1233 units |
| 111 | c3a2c | c3a2f | c3a2b | yes | 708 | 0 | drop 1, jump 1 |  |
| 112 | c3a2b | c3a2c | c3a2a | **no** | 0 | 0 |  | no way to: change level (aim -1192 2 -464; from 528 872 640, 1078 of 4734 places reachable, nearest -240 536 640); nearest 1553 units |
| 113 | c3a2a | c3a2b | c3a2 | **no** | 0 | 0 |  | no way to: change level (aim -1784 -384 1064; from -856 -8 -512, 410 of 23176 places reachable, nearest -1784 -8 -509); nearest 1617 units |
| 114 | c3a2 | c3a2a | c3a2e | **no** | 0 | 0 |  | no floor in the entry box ([-1112.0, 1224.0, -304.0], [-1080.0, 1256.0, -228.0]) |
| 115 | c3a2e | c3a2 | c3a1b | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim 1860 740 2300; from 2024 280 384, 16008 of 20185 places reachable, nearest 1992 1464 2008); nearest 792 units |
| 116 | c3a1b | c3a2e | c3a1a | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim -656 1494 -129; from 860 -528 -352, 11959 of 12667 places reachable, nearest -660 1488 -264); nearest 135 units |
| 117 | c3a1a | c3a1b | c3a1 | **no** | 0 | 0 |  | no way to: change level (aim -2064 1284 720; from -2888 2076 784, 14657 of 25897 places reachable, nearest -2520 1276 963); nearest 517 units |
| 118 | c3a1 | c3a1a | c2a5g | yes | 5876 | 0 | break 2, climb 1, drop 1, jump 1 |  |
| 119 | c2a5g | c3a1 | c2a5f | **no** | 0 | 0 |  | no way to: change level (aim 1182 -2471 -1762; from 2614 2494 -1888, 5312 of 46103 places reachable, nearest 2150 1598 -1928); nearest 4186 units |
| 120 | c2a5f | c2a5g | c2a5e | **no** | 0 | 0 |  | no way to: change level (aim 648 2672 -1584; from -728 364 -1808, 8536 of 46517 places reachable, nearest 1048 1660 -1664); nearest 1091 units |
| 121 | c2a5e | c2a5f | c2a5d | yes | 12144 | 0 | break 7, drop 3 |  |
| 122 | c2a5d | c2a5e | c2a5c | **no** | 0 | 0 |  | no way to: change level (aim -108 -684 28; from -552 1192 -1152, 3236 of 7835 places reachable, nearest -40 -8 -1152); nearest 1362 units |
| 123 | c2a5c | c2a5d | c2a5b | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim 1544 -48 -80; from -216 -824 -224, 16933 of 155759 places reachable, nearest 1368 -152 -169); nearest 223 units |
| 124 | c2a5b | c2a5c | c2a5a | **no** | 0 | 0 |  | no way to: change level (aim 84 1104 -88; from -2264 2424 50, 20042 of 28115 places reachable, nearest -24 1288 -82); nearest 213 units |
| 125 | c2a5a | c2a5b | c2a5x | **no** | 0 | 0 |  | no way to: change level (aim 800 1148 840; from -1192 808 817, 38 of 126935 places reachable, nearest -1032 824 808); nearest 1861 units |
| 126 | c2a5x | c2a5a | c2a5w | **no** | 0 | 0 |  | no way to: change level (aim 450 -1087 976; from 2424 -1080 501, 464 of 124220 places reachable, nearest 1400 -344 896); nearest 1209 units |
| 127 | c2a5w | c2a5x | c2a5 | yes | 4076 | 0 | drop 3, jump 1 |  |
| 128 | c2a5 | c2a5w | c2a4g | yes | 11819 | 1 | door 4, drop 6, jump 43 |  |
| 129 | c2a4g | c2a5 | c2a4e | yes | 2550 | 2 | break 7, door 17, drop 2 |  |
| 130 | c2a4e | c2a4g | c2a4d | yes | 2269 | 2 | door 13 |  |
| 131 | c2a4d | c2a4e | c2a4c | yes | 5932 | 3 | door 15, drop 1 | door doubledoors opens by itself or a scene: wait |
| 132 | c2a4c | c2a4d | c2a4b | **no** | 0 | 0 |  | no way to: change level (aim -1680 -584 -392; from -56 -2648 -1376, 1274 of 29838 places reachable, nearest -40 -1960 -1682); nearest 2499 units |
| 133 | c2a4b | c2a4c | c2a4a | **no** | 0 | 0 |  | no way to: change level (aim 1196 144 -120; from -648 -2616 -448, 12502 of 18502 places reachable, nearest 1192 136 -928); nearest 808 units |
| 134 | c2a4a | c2a4b | c2a4 | **no** | 0 | 0 |  | no way to: change level (aim 104 -1716 128; from -1320 -304 -188, 12276 of 16659 places reachable, nearest 104 -1376 0); nearest 363 units |
| 135 | c2a4 | c2a4a | c2a3e | **no** | 0 | 0 |  | no way to: change level (aim -1511 16 896; from -104 728 100, 11738 of 22887 places reachable, nearest -1416 -168 304); nearest 627 units |
| 136 | c2a3e | c2a4 | c2a3d | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim 1612 -2640 2664; from -2252 120 136, 2865 of 20075 places reachable, nearest -1340 -136 304); nearest 4534 units |
| 137 | c2a3d | c2a3e | c2a3c | **no** | 0 | 0 |  | no way to: change level (aim 2256 408 284; from -2336 -616 768, 320 of 20908 places reachable, nearest -2240 -440 768); nearest 4601 units |
| 138 | c2a3c | c2a3d | c2a3b | **no** | 0 | 0 |  | no way to: change level (aim 3540 1576 700; from 1800 320 168, 1 of 8982 places reachable, nearest 1800 320 168); nearest 2211 units |
| 139 | c2a3b | c2a3c | c2a3a | **no** | 0 | 0 |  | no way to: change level (aim 1504 1758 938; from -692 2148 1116, 12124 of 20592 places reachable, nearest 1500 1940 848); nearest 203 units |
| 140 | c2a3a | c2a3b | c2a3 | yes | 8601 | 0 | crouch 10, door 3, drop 5, jump 4 |  |
| 141 | c2a3 | c2a3a | c2a2g | **no** | 0 | 0 |  | no way to: change level (aim -20 1740 1580; from -600 52 516, 2962 of 16601 places reachable, nearest -200 196 540); nearest 1871 units |
| 142 | c2a2g | c2a3 | c2a2h | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim -54 -416 -620; from 1732 -1728 -1504, 16330 of 20794 places reachable, nearest -60 -416 -784); nearest 164 units |
| 143 | c2a2h | c2a2g | c2a2g | **no** | 0 | 0 |  | the level change is fired by the map itself: wait; no way to: change level (aim -54 -416 -620; from -40 -420 -784, 12224 of 14177 places reachable, nearest -56 -420 -784); nearest 164 units |
| 144 | c2a2g | c2a2h | c2a2f | **no** | 0 | 0 |  | no way to: change level (aim -1644 -3412 -312; from -60 -416 -724, 16333 of 20794 places reachable, nearest -1500 -3408 -248); nearest 158 units |
| 145 | c2a2f | c2a2g | c2a2e | yes | 6797 | 0 | drop 1, jump 2 |  |
| 146 | c2a2e | c2a2f | c2a2d | **no** | 0 | 0 |  | no way to: use func_rot_button  (aim 1755 -989 -400; from -520 -2672 480, 29656 of 35974 places reachable, nearest 1672 -992 -628); nearest 243 units |
| 147 | c2a2d | c2a2e | c2a2c | yes | 8288 | 3 | climb 1, door 8, jump 1 |  |
| 148 | c2a2c | c2a2d | c2a2b1 | yes | 3393 | 0 |  |  |
| 149 | c2a2b1 | c2a2c | c2a2a | yes | 6119 | 0 | drop 3, jump 2 |  |
| 150 | c2a2a | c2a2b1 | c2a2b2 | yes | 4650 | 0 | drop 3, jump 3 |  |
| 151 | c2a2b2 | c2a2a | c2a2a | yes | 151 | 0 |  |  |
| 152 | c2a2a | c2a2b2 | c2a2 | yes | 4532 | 0 | drop 1, jump 1 |  |
| 153 | c2a2 | c2a2a | c2a1 | **no** | 0 | 0 |  | no way to: change level (aim -2460 -2216 -1272; from -1220 -1568 -1952, 4821 of 14315 places reachable, nearest -1732 -2224 -1936); nearest 985 units |
| 154 | c2a1 | c2a2 | c1a4j | yes | 4098 | 0 | break 3, door 5 |  |
| 155 | c1a4j | c2a1 | c1a4g | **no** | 0 | 0 |  | no way to: change level (aim 327 -870 748; from 112 -1264 0, 1858 of 7186 places reachable, nearest 464 -864 0); nearest 760 units |
| 156 | c1a4g | c1a4j | c1a4i | **no** | 0 | 0 |  | no way to: change level (aim -608 -1230 267; from 2648 -1420 -2649, 5290 of 23474 places reachable, nearest 1704 -956 -2591); nearest 3686 units |
| 157 | c1a4i | c1a4g | c1a4b | **no** | 0 | 0 |  | no way to: change level (aim -58 -1100 -951; from -600 -1283 -1667, 10481 of 12985 places reachable, nearest -88 -1107 -1016); nearest 72 units |
| 158 | c1a4b | c1a4i | c1a4k | **no** | 0 | 0 |  | no way to: change level (aim -636 -3563 -1278; from -1177 -1188 -1127, 18149 of 26120 places reachable, nearest -633 -2516 -2418); nearest 1548 units |
| 159 | c1a4k | c1a4b | c1a4 | **no** | 0 | 0 |  | no way to: change level (aim -2048 -2482 -3206; from -2664 -799 -1512, 10372 of 19992 places reachable, nearest -2056 -1359 -3472); nearest 1154 units |
| 160 | c1a4 | c1a4k | c1a3 | **no** | 0 | 0 |  | no way to: change level (aim -2566 3098 -560; from -104 -2376 -3242, 316 of 43192 places reachable, nearest -152 -2120 -3245); nearest 6345 units |
| 161 | c1a3 | c1a4 | c1a3c | **no** | 0 | 0 |  | no way to: change level (aim -60 -1614 280; from 1072 1064 0, 7202 of 12227 places reachable, nearest -416 -712 -80); nearest 1034 units |
| 162 | c1a3c | c1a3 | c1a3b | **no** | 0 | 0 |  | no way to: change level (aim -968 -1516 660; from -1816 -1016 -336, 1032 of 203454 places reachable, nearest -1288 -1032 114); nearest 797 units |
| 163 | c1a3b | c1a3c | c1a3a | **no** | 0 | 0 |  | no way to: change level (aim 192 -1028 144; from -952 -1592 128, 9323 of 238931 places reachable, nearest 184 -1032 0); nearest 144 units |
| 164 | c1a3a | c1a3b | c1a3d | yes | 6291 | 3 | door 10, drop 3, jump 2 |  |
| 165 | c1a3d | c1a3a | c1a3 | yes | 2814 | 1 | door 4, drop 4, jump 3 |  |
| 166 | c1a3 | c1a3d | c1a2b | **no** | 0 | 0 |  | no way to: change level (aim -74 1580 543; from 368 -744 16, 1442 of 12227 places reachable, nearest 368 24 -280); nearest 1815 units |
| 167 | c1a2b | c1a3 | c1a2a | **no** | 0 | 0 |  | no way to: change level (aim 1888 -608 170; from -324 -1576 1236, 909 of 13359 places reachable, nearest -196 -1512 508); nearest 2297 units |
| 168 | c1a2a | c1a2b | c1a2 | yes | 3849 | 0 | climb 1, drop 4, jump 1 |  |
| 169 | c1a2 | c1a2a | c1a2d | **no** | 0 | 0 |  | no way to: change level (aim 1327 -1522 -512; from -578 -108 -576, 6963 of 9226 places reachable, nearest 1326 -1308 -576); nearest 223 units |
