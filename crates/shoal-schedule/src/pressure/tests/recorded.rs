//! What `scripts/measure_pressure.py` recorded in machines of 944 MiB, every
//! other second. Memory is in MiB.

pub(super) struct Row {
    pub(super) millis: u64,
    pub(super) host: Counted,
    pub(super) work: Counted,
}

/// What one side's readings counted: memory in use, full stall over ten
/// seconds in percent, evictions, and MiB evicted for want of room, evicted
/// for any reason, and read back.
pub(super) struct Counted(
    pub(super) u64,
    pub(super) f64,
    pub(super) u64,
    pub(super) u64,
    pub(super) u64,
    pub(super) u64,
);

const fn row(millis: u64, host: Counted, work: Counted) -> Row {
    Row { millis, host, work }
}

pub(super) type Case = (&'static str, &'static [Row]);

pub(super) const HARMLESS: &[Case] = &[
    (
        "backup-in-work",
        &[
            row(
                0,
                Counted(127, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2050,
                Counted(128, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4110,
                Counted(299, 0.0, 0, 0, 166, 0),
                Counted(599, 0.0, 82, 166, 166, 0),
            ),
            row(
                6170,
                Counted(299, 0.0, 0, 0, 782, 0),
                Counted(599, 0.0, 390, 782, 782, 0),
            ),
            row(
                8240,
                Counted(299, 0.0, 0, 0, 1398, 0),
                Counted(599, 0.0, 698, 1398, 1398, 0),
            ),
            row(
                10310,
                Counted(299, 0.0, 0, 0, 2022, 0),
                Counted(599, 0.0, 1010, 2022, 2022, 0),
            ),
            row(
                12370,
                Counted(295, 0.0, 0, 0, 2638, 64),
                Counted(599, 0.0, 1318, 2638, 2638, 64),
            ),
            row(
                14440,
                Counted(299, 0.0, 0, 0, 3262, 688),
                Counted(599, 0.0, 1629, 3262, 3262, 688),
            ),
            row(
                16520,
                Counted(299, 0.0, 0, 0, 3886, 1312),
                Counted(599, 0.0, 1941, 3886, 3886, 1312),
            ),
            row(
                18580,
                Counted(299, 0.0, 0, 0, 4502, 1928),
                Counted(599, 0.0, 2249, 4502, 4502, 1928),
            ),
        ],
    ),
    (
        "backup-outside",
        &[
            row(
                0,
                Counted(136, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2060,
                Counted(137, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4140,
                Counted(383, 0.0, 12935, 50, 50, 0),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                6210,
                Counted(379, 0.0, 171715, 670, 670, 0),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                8290,
                Counted(379, 0.0, 330435, 1290, 1290, 0),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                10360,
                Counted(379, 0.0, 489155, 1910, 1910, 0),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                12440,
                Counted(379, 0.0, 652995, 2550, 2550, 88),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                14520,
                Counted(379, 0.0, 809059, 3160, 3160, 710),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                16570,
                Counted(379, 0.0, 965218, 3770, 3770, 1318),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
            row(
                18630,
                Counted(381, 0.0, 1123938, 4390, 4390, 1942),
                Counted(200, 0.0, 0, 0, 0, 0),
            ),
        ],
    ),
    (
        "compaction",
        &[
            row(
                0,
                Counted(131, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2050,
                Counted(132, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4059,
                Counted(297, 0.0, 32015, 124, 177, 0),
                Counted(122, 0.0, 0, 0, 0, 0),
            ),
            row(
                6070,
                Counted(574, 0.0, 135487, 528, 799, 0),
                Counted(190, 0.0, 0, 0, 0, 0),
            ),
            row(
                8070,
                Counted(371, 0.0, 287039, 1120, 1391, 0),
                Counted(190, 0.0, 0, 0, 0, 0),
            ),
            row(
                10080,
                Counted(387, 0.0, 426815, 1666, 1937, 0),
                Counted(212, 0.0, 0, 0, 0, 0),
            ),
            row(
                12080,
                Counted(401, 0.0, 596799, 2330, 2601, 0),
                Counted(16, 0.0, 0, 0, 0, 0),
            ),
            row(
                14090,
                Counted(431, 0.0, 745791, 2912, 3183, 568),
                Counted(250, 0.0, 0, 0, 0, 0),
            ),
            row(
                16090,
                Counted(293, 0.0, 894786, 3494, 3771, 1165),
                Counted(94, 0.0, 0, 0, 0, 0),
            ),
            row(
                18100,
                Counted(554, 0.0, 1064197, 4156, 4433, 1773),
                Counted(371, 0.0, 0, 0, 0, 0),
            ),
        ],
    ),
    (
        "capped-neighbour",
        &[
            row(
                0,
                Counted(130, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2009,
                Counted(132, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4019,
                Counted(362, 2.0, 0, 0, 138, 57),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                6020,
                Counted(363, 2.0, 0, 0, 295, 214),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                8029,
                Counted(363, 3.1, 0, 0, 383, 302),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                10030,
                Counted(363, 3.2, 0, 0, 526, 445),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                12040,
                Counted(363, 3.2, 0, 0, 662, 581),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                14040,
                Counted(363, 3.0, 0, 0, 791, 710),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                16050,
                Counted(363, 3.0, 0, 0, 937, 856),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                18060,
                Counted(363, 3.2, 0, 0, 1088, 1007),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
        ],
    ),
    (
        "capped-neighbour-beside-reader",
        &[
            row(
                0,
                Counted(141, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2130,
                Counted(142, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4360,
                Counted(410, 0.0, 0, 0, 88, 7),
                Counted(457, 0.0, 0, 0, 0, 0),
            ),
            row(
                6450,
                Counted(401, 5.6, 32439, 126, 242, 35),
                Counted(687, 0.0, 0, 126, 126, 0),
            ),
            row(
                8520,
                Counted(405, 7.7, 35511, 138, 287, 68),
                Counted(699, 0.0, 0, 138, 138, 0),
            ),
            row(
                10530,
                Counted(406, 6.6, 44215, 172, 360, 107),
                Counted(681, 0.0, 0, 172, 172, 0),
            ),
            row(
                12650,
                Counted(402, 5.6, 47287, 184, 411, 146),
                Counted(693, 0.0, 0, 184, 184, 0),
            ),
            row(
                14710,
                Counted(402, 4.8, 55991, 218, 482, 183),
                Counted(675, 0.0, 0, 218, 218, 0),
            ),
            row(
                16720,
                Counted(403, 4.3, 55991, 218, 520, 221),
                Counted(699, 0.0, 0, 218, 218, 0),
            ),
            row(
                18720,
                Counted(403, 3.9, 62135, 242, 584, 261),
                Counted(691, 0.0, 0, 242, 242, 0),
            ),
        ],
    ),
];

pub(super) const THRASHING: &[Case] = &[
    (
        "work-thrashes",
        &[
            row(
                0,
                Counted(132, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2009,
                Counted(133, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4010,
                Counted(762, 0.0, 0, 0, 111, 0),
                Counted(600, 6.9, 318, 111, 111, 0),
            ),
            row(
                6020,
                Counted(762, 17.4, 0, 0, 184, 0),
                Counted(599, 23.6, 522, 184, 184, 0),
            ),
            row(
                8020,
                Counted(762, 28.9, 0, 0, 250, 48),
                Counted(600, 33.4, 696, 250, 250, 48),
            ),
            row(
                10020,
                Counted(762, 36.7, 0, 0, 321, 118),
                Counted(599, 34.2, 877, 321, 321, 118),
            ),
            row(
                12050,
                Counted(762, 31.1, 0, 0, 346, 144),
                Counted(599, 31.3, 944, 346, 346, 144),
            ),
            row(
                14100,
                Counted(762, 28.0, 0, 0, 378, 176),
                Counted(599, 25.8, 1027, 378, 378, 176),
            ),
            row(
                16180,
                Counted(762, 23.3, 0, 0, 433, 231),
                Counted(599, 21.7, 1181, 433, 433, 231),
            ),
            row(
                18240,
                Counted(762, 20.0, 0, 0, 489, 287),
                Counted(599, 19.2, 1334, 489, 489, 287),
            ),
        ],
    ),
    (
        "work-thrashes-slow-swap",
        &[
            row(
                0,
                Counted(136, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2050,
                Counted(137, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4120,
                Counted(750, 0.0, 0, 0, 16, 0),
                Counted(599, 7.2, 48, 16, 16, 0),
            ),
            row(
                6180,
                Counted(750, 17.4, 0, 0, 57, 0),
                Counted(600, 23.5, 159, 57, 57, 0),
            ),
            row(
                8230,
                Counted(750, 31.8, 0, 0, 97, 0),
                Counted(600, 37.2, 271, 97, 97, 0),
            ),
            row(
                10280,
                Counted(750, 43.8, 0, 0, 139, 0),
                Counted(600, 48.4, 387, 139, 139, 0),
            ),
            row(
                12280,
                Counted(752, 53.6, 0, 0, 170, 0),
                Counted(600, 57.5, 475, 170, 170, 0),
            ),
            row(
                14290,
                Counted(752, 61.7, 0, 0, 171, 0),
                Counted(600, 65.0, 476, 171, 171, 0),
            ),
            row(
                16290,
                Counted(752, 68.2, 0, 0, 172, 0),
                Counted(599, 71.2, 478, 172, 172, 0),
            ),
            row(
                18290,
                Counted(752, 73.6, 0, 0, 173, 2),
                Counted(599, 76.2, 482, 173, 173, 2),
            ),
        ],
    ),
    (
        "work-thrashes-uncapped",
        &[
            row(
                0,
                Counted(129, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2050,
                Counted(130, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4110,
                Counted(944, 0.0, 3989, 8, 8, 0),
                Counted(840, 0.9, 0, 4, 4, 0),
            ),
            row(
                6180,
                Counted(944, 10.5, 31163, 76, 110, 0),
                Counted(841, 15.2, 0, 106, 106, 0),
            ),
            row(
                8230,
                Counted(944, 26.2, 44832, 110, 165, 0),
                Counted(840, 28.8, 0, 161, 161, 0),
            ),
            row(
                10290,
                Counted(944, 39.0, 66625, 161, 276, 0),
                Counted(841, 39.9, 0, 271, 271, 0),
            ),
            row(
                12320,
                Counted(912, 49.5, 138730, 263, 430, 7),
                Counted(783, 49.1, 0, 425, 425, 7),
            ),
            row(
                14330,
                Counted(890, 55.9, 222683, 330, 497, 47),
                Counted(757, 56.2, 0, 492, 492, 47),
            ),
            row(
                16329,
                Counted(944, 53.2, 235757, 373, 540, 153),
                Counted(820, 46.0, 0, 535, 535, 153),
            ),
            row(
                18340,
                Counted(934, 44.0, 268497, 440, 607, 207),
                Counted(807, 37.7, 0, 602, 602, 207),
            ),
        ],
    ),
    (
        "outside-thrashes",
        &[
            row(
                0,
                Counted(135, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                2050,
                Counted(137, 0.0, 0, 0, 0, 0),
                Counted(0, 0.0, 0, 0, 0, 0),
            ),
            row(
                4110,
                Counted(944, 0.0, 2323, 4, 4, 0),
                Counted(100, 0.0, 0, 0, 0, 0),
            ),
            row(
                6270,
                Counted(944, 10.0, 27965, 62, 96, 0),
                Counted(93, 0.0, 0, 7, 7, 0),
            ),
            row(
                8320,
                Counted(944, 25.5, 42833, 101, 165, 0),
                Counted(91, 0.0, 0, 9, 9, 0),
            ),
            row(
                10370,
                Counted(944, 38.5, 63755, 148, 248, 0),
                Counted(83, 0.0, 0, 17, 17, 0),
            ),
            row(
                12580,
                Counted(944, 49.1, 131193, 271, 482, 5),
                Counted(68, 0.0, 0, 32, 32, 0),
            ),
            row(
                14580,
                Counted(944, 57.0, 174001, 330, 541, 51),
                Counted(34, 0.0, 0, 67, 67, 0),
            ),
            row(
                16590,
                Counted(889, 56.5, 329998, 450, 661, 112),
                Counted(1, 0.0, 0, 102, 102, 2),
            ),
            row(
                18590,
                Counted(914, 49.1, 329998, 450, 661, 133),
                Counted(1, 0.0, 0, 102, 102, 3),
            ),
        ],
    ),
];

/// Thrashes without stall past a stop level: other faults go on meanwhile.
pub(super) const CODE: Case = (
    "code-past-limit",
    &[
        row(
            0,
            Counted(126, 0.0, 0, 0, 0, 0),
            Counted(0, 0.0, 0, 0, 0, 0),
        ),
        row(
            2000,
            Counted(127, 0.0, 0, 0, 0, 0),
            Counted(0, 0.0, 0, 0, 0, 0),
        ),
        row(
            4030,
            Counted(193, 0.0, 0, 0, 50, 0),
            Counted(599, 0.0, 24, 50, 50, 0),
        ),
        row(
            6090,
            Counted(262, 0.0, 0, 0, 216, 99),
            Counted(599, 0.0, 107, 216, 216, 99),
        ),
        row(
            8090,
            Counted(267, 0.0, 0, 0, 352, 230),
            Counted(598, 0.0, 175, 352, 352, 230),
        ),
        row(
            10120,
            Counted(276, 0.0, 0, 0, 482, 358),
            Counted(599, 0.0, 240, 482, 482, 358),
        ),
        row(
            12130,
            Counted(283, 0.0, 0, 0, 576, 448),
            Counted(599, 0.0, 287, 576, 576, 448),
        ),
        row(
            14130,
            Counted(278, 0.0, 0, 0, 662, 531),
            Counted(598, 0.0, 330, 662, 662, 531),
        ),
        row(
            16129,
            Counted(293, 0.0, 0, 0, 754, 623),
            Counted(599, 0.0, 464, 754, 754, 623),
        ),
        row(
            18170,
            Counted(208, 0.2, 0, 0, 904, 772),
            Counted(599, 0.2, 847, 904, 904, 772),
        ),
    ],
);
