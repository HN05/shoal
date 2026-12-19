// The order in which a space's watch cursor takes reads of an item, as
// docs/design/links.md (Watches) describes it: the daemon's own reads,
// numbered as they begin, the reads a poll takes from another machine's,
// which tell only the second they began in, a watch's start, and the trim
// of the guards of spaces that are gone. Each action names the code it
// models: `CursorGuards` in `crates/shoal-links/src/wait/cursor_guards.rs`,
// `WatchStarts` and its `Latest` in `crates/shoal-links/src/wait/starts.rs`,
// `Observed` in `crates/shoal-links/src/wait/sharing.rs`, `record_poll` in
// `crates/shoal-links/src/wait/activity.rs` and `record_watch_start` in
// `crates/shoal-links/src/wait/start.rs`.
//
// One item and one space. A read shows the item as the forge held it when
// the read began, so a read that began later shows no older version. Reads
// finish in any order. The write that records a read checks and notes the
// guards in one step: the store runs a write whole once queued, even when
// the wait that queued it times out, and a write never queued records
// nothing.
module cursor {
  pure val MAX_SECOND = 3
  pure val MAX_VERSION = 3
  pure val MAX_READS = 6
  pure val MAX_IN_FLIGHT = 3
  // No read, second or mark.
  pure val NONE = -1

  // A read a poll records: one of the daemon's own, by its number and the
  // second it began in, or one taken from another machine's read, by the
  // second that read began in (`CursorRead`).
  type Read = Own({ read: int, at: int }) | Taken(int)

  type Poll = { read: Read, version: int }

  // What `WatchStarts` keeps of the cursor (`Latest`).
  type Latest = { own: int, ownAt: int, taken: int, noted: int }

  pure val NO_LATEST: Latest = { own: NONE, ownAt: NONE, taken: NONE, noted: NONE }

  // The second the read began in.
  pure def began(read: Read): int = match read {
    | Own(own) => own.at
    | Taken(second) => second
  }

  // Whether the cursor took a read that began after `read` (`Latest::after`).
  pure def after(latest: Latest, read: Read): bool = match read {
    | Own(own) => latest.own > own.read or (latest.taken != NONE and latest.taken >= own.at)
    | Taken(second) => (latest.ownAt != NONE and latest.ownAt >= second)
        or (latest.taken != NONE and latest.taken >= second)
  }

  // `Latest::took`, noted when the daemon's reads stood at `noted`.
  pure def took(latest: Latest, read: Read, noted: int): Latest = match read {
    | Own(own) => if (own.read > latest.own)
        { ...latest, own: own.read, ownAt: own.at, noted: noted }
      else { ...latest, noted: noted }
    | Taken(second) => {
        ...latest,
        taken: if (second > latest.taken) second else latest.taken,
        noted: noted,
      }
  }

  var currentSecond: int
  // The item's version on the forge.
  var forgeVersion: int
  // The lowest and highest version the forge held in each second.
  var versionsBySecond: int -> { low: int, high: int }
  // The number the daemon's next read takes (`WatchStarts::reads`).
  var reads: int
  var inFlight: Set[Poll]
  var present: bool
  // The version the cursor holds, and whether it has an update that its
  // watch has not acknowledged, which holds the cursor's snapshot.
  var cursor: int
  var pending: bool
  var latest: Latest
  // When `Observed` last noted the cursor recorded a read.
  var observed: int
  // The mark the background poll took before it listed the present spaces,
  // and whether the list held the space.
  var listed: { mark: int, present: bool }
  // A recording set the cursor back to an older version.
  var rewound: bool

  action init = all {
    currentSecond' = 0,
    forgeVersion' = 0,
    versionsBySecond' = Map(0 -> { low: 0, high: 0 }),
    reads' = 0,
    inFlight' = Set(),
    present' = false,
    cursor' = NONE,
    pending' = false,
    latest' = NO_LATEST,
    observed' = NONE,
    listed' = { mark: NONE, present: false },
    rewound' = false,
  }

  action keepForge = all {
    currentSecond' = currentSecond,
    forgeVersion' = forgeVersion,
    versionsBySecond' = versionsBySecond,
  }
  action keepCursor = all {
    cursor' = cursor,
    pending' = pending,
    latest' = latest,
    observed' = observed,
    rewound' = rewound,
  }

  action tick = all {
    currentSecond < MAX_SECOND,
    currentSecond' = currentSecond + 1,
    versionsBySecond' =
      versionsBySecond.put(currentSecond + 1, { low: forgeVersion, high: forgeVersion }),
    forgeVersion' = forgeVersion,
    reads' = reads,
    inFlight' = inFlight,
    present' = present,
    keepCursor,
    listed' = listed,
  }

  // The item changes on the forge.
  action change = all {
    forgeVersion < MAX_VERSION,
    forgeVersion' = forgeVersion + 1,
    versionsBySecond' =
      versionsBySecond.setBy(currentSecond, s => { ...s, high: forgeVersion + 1 }),
    currentSecond' = currentSecond,
    reads' = reads,
    inFlight' = inFlight,
    present' = present,
    keepCursor,
    listed' = listed,
  }

  action create = all {
    not(present),
    present' = true,
    keepForge,
    reads' = reads,
    inFlight' = inFlight,
    keepCursor,
    listed' = listed,
  }

  // A poll of the space reads the item itself (`poll_start`).
  action beginOwn = all {
    present,
    reads < MAX_READS,
    inFlight.size() < MAX_IN_FLIGHT,
    inFlight' =
      inFlight.union(Set({ read: Own({ read: reads, at: currentSecond }), version: forgeVersion })),
    reads' = reads + 1,
    keepForge,
    present' = present,
    keepCursor,
    listed' = listed,
  }

  // A poll takes another machine's read, which began in `s` and saw a
  // version the forge held then.
  action take(s: int, version: int): bool = all {
    present,
    s <= currentSecond,
    versionsBySecond.get(s).low <= version,
    version <= versionsBySecond.get(s).high,
    inFlight.size() < MAX_IN_FLIGHT,
    inFlight' = inFlight.union(Set({ read: Taken(s), version: version })),
    reads' = reads,
    keepForge,
    present' = present,
    keepCursor,
    listed' = listed,
  }

  // A poll ends without queueing its write, as when its wait times out
  // first.
  action abandon(p: Poll): bool = all {
    inFlight.contains(p),
    inFlight' = inFlight.exclude(Set(p)),
    reads' = reads,
    keepForge,
    present' = present,
    keepCursor,
    listed' = listed,
  }

  // Whether `Observed` refuses a taken read that began in `s`
  // (`Observed::recorded_since`).
  def recordedSince(s: int): bool = observed != NONE and observed >= s

  // The write that records poll `p` (`record_poll`): `CursorGuards::fresh`
  // drops it when the cursor took a later read, a cursor with an update
  // pending keeps its snapshot, and otherwise the cursor takes the read and
  // `CursorGuards::took` notes it, as recorded at `recordedAt`, which the
  // poll read before it claimed the space.
  action record(p: Poll, recordedAt: int): bool = all {
    inFlight.contains(p),
    began(p.read) <= recordedAt,
    recordedAt <= currentSecond,
    val stale = after(latest, p.read) or match p.read {
      | Taken(s) => recordedSince(s)
      | Own(_) => false
    }
    if (stale or pending) keepCursor
    else all {
      cursor' = p.version,
      pending' = (p.version != cursor),
      latest' = took(latest, p.read, reads),
      observed' = if (recordedAt > observed) recordedAt else observed,
      rewound' = (rewound or p.version < cursor),
    },
    inFlight' = inFlight.exclude(Set(p)),
    reads' = reads,
    keepForge,
    present' = present,
    listed' = listed,
  }

  // The watch acknowledges its update.
  action acknowledge = all {
    pending,
    pending' = false,
    cursor' = cursor,
    latest' = latest,
    observed' = observed,
    rewound' = rewound,
    keepForge,
    reads' = reads,
    inFlight' = inFlight,
    present' = present,
    listed' = listed,
  }

  // The watch starts again from a read it makes holding the space's claim,
  // so no poll records meanwhile and the read is the latest when recorded
  // (`record_watch_start`).
  action startWatch = all {
    present,
    reads < MAX_READS,
    val read = Own({ read: reads, at: currentSecond })
    all {
      cursor' = forgeVersion,
      pending' = pending,
      latest' = took(latest, read, reads + 1),
      observed' = if (currentSecond > observed) currentSecond else observed,
      rewound' = (rewound or forgeVersion < cursor),
    },
    reads' = reads + 1,
    inFlight' = inFlight,
    keepForge,
    present' = present,
    listed' = listed,
  }

  // The background poll takes a mark, then lists the present spaces
  // (`WatchStarts::mark`).
  action list = all {
    listed.mark == NONE,
    listed' = { mark: reads + 1, present: present },
    reads' = reads + 1,
    keepForge,
    inFlight' = inFlight,
    present' = present,
    keepCursor,
  }

  // It trims the guards to the spaces its list held. `WatchStarts` keeps
  // what was noted since its mark; `Observed` keeps only the listed spaces'
  // (`keep_spaces`).
  action trim = all {
    listed.mark != NONE,
    if (listed.present) all { latest' = latest, observed' = observed }
    else all {
      latest' = if (latest.noted >= listed.mark) latest else NO_LATEST,
      observed' = NONE,
    },
    listed' = { mark: NONE, present: false },
    cursor' = cursor,
    pending' = pending,
    rewound' = rewound,
    keepForge,
    reads' = reads,
    inFlight' = inFlight,
    present' = present,
  }

  action step = any {
    tick,
    change,
    create,
    beginOwn,
    nondet s = 0.to(MAX_SECOND).oneOf()
    nondet version = 0.to(MAX_VERSION).oneOf()
    take(s, version),
    all {
      inFlight != Set(),
      nondet p = inFlight.oneOf()
      nondet recordedAt = 0.to(MAX_SECOND).oneOf()
      any { record(p, recordedAt), abandon(p) },
    },
    acknowledge,
    startWatch,
    list,
    trim,
  }

  // No recording sets the cursor back to a version older than it holds.
  val neverRewinds: bool = not(rewound)

  val invariants: bool = neverRewinds

  // The failure of #5314: right after a restart the background poll reads
  // the item before it changes, a wait reads it after and records first,
  // and the watch acknowledges the update before the background poll's
  // write comes.
  run aPollThatBeganBeforeARecordedReadIsDroppedTest =
    init
      .then(create)
      .then(beginOwn)
      .then(change)
      .then(beginOwn)
      .then(record({ read: Own({ read: 1, at: 0 }), version: 1 }, 0))
      .then(acknowledge)
      .then(record({ read: Own({ read: 0, at: 0 }), version: 0 }, 0))
      .then(all { assert(cursor == 1 and not(rewound)), keepEverything })

  // A read taken from another machine that began in a later second than
  // the poll's own read orders after it.
  run anOwnReadIsDroppedAfterALaterTakenReadTest =
    init
      .then(create)
      .then(beginOwn)
      .then(tick)
      .then(change)
      .then(take(1, 1))
      .then(record({ read: Taken(1), version: 1 }, 1))
      .then(acknowledge)
      .then(record({ read: Own({ read: 0, at: 0 }), version: 0 }, 1))
      .then(all { assert(cursor == 1 and not(rewound)), keepEverything })

  // A space created after the background poll listed the present spaces
  // keeps the read it took before the trim.
  run aSpaceCreatedAfterTheListKeepsItsGuardTest =
    init
      .then(list)
      .then(create)
      .then(beginOwn)
      .then(change)
      .then(beginOwn)
      .then(record({ read: Own({ read: 2, at: 0 }), version: 1 }, 0))
      .then(acknowledge)
      .then(trim)
      .then(record({ read: Own({ read: 1, at: 0 }), version: 0 }, 0))
      .then(all { assert(cursor == 1 and not(rewound)), keepEverything })

  action keepEverything = all {
    keepForge,
    reads' = reads,
    inFlight' = inFlight,
    present' = present,
    keepCursor,
    listed' = listed,
  }
}
