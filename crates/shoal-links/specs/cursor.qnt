// The actions model `CursorGuards` in `wait/cursor_guards.rs`, `WatchStarts`
// and `Latest` in `wait/starts.rs`, `Observed` in `wait/sharing.rs`,
// `record_poll` in `wait/activity.rs` and `record_watch_start` in
// `wait/start.rs`, under `crates/shoal-links/src`.
module cursor {
  pure val MAX_SECOND = 3
  pure val MAX_VERSION = 3
  pure val MAX_READS = 6
  pure val MAX_IN_FLIGHT = 3
  pure val NONE = -1

  // Models `CursorRead`.
  type Read = Own({ read: int, at: int }) | Taken(int)

  type Poll = { read: Read, version: int }

  // Models `Latest`.
  type Latest = { own: int, ownAt: int, taken: int, noted: int }

  pure val NO_LATEST: Latest = { own: NONE, ownAt: NONE, taken: NONE, noted: NONE }

  pure def began(read: Read): int = match read {
    | Own(own) => own.at
    | Taken(second) => second
  }

  // Models `Latest::after`.
  pure def after(latest: Latest, read: Read): bool = match read {
    | Own(own) => latest.own > own.read or (latest.taken != NONE and latest.taken >= own.at)
    | Taken(second) => (latest.ownAt != NONE and latest.ownAt >= second)
        or (latest.taken != NONE and latest.taken >= second)
  }

  // Models `Latest::took`.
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
  var forgeVersion: int
  var versionsBySecond: int -> { low: int, high: int }
  // Models `WatchStarts::reads`.
  var reads: int
  var inFlight: Set[Poll]
  var present: bool
  var cursor: int
  var pending: bool
  var latest: Latest
  // Models `Observed`.
  var observed: int
  var listed: { mark: int, present: bool }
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

  // Models `poll_start`.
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

  action abandon(p: Poll): bool = all {
    inFlight.contains(p),
    inFlight' = inFlight.exclude(Set(p)),
    reads' = reads,
    keepForge,
    present' = present,
    keepCursor,
    listed' = listed,
  }

  // Models `Observed::recorded_since`.
  def recordedSince(s: int): bool = observed != NONE and observed >= s

  // Models `record_poll`, `CursorGuards::fresh` and `CursorGuards::took`.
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

  // Models `record_watch_start`.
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

  // Models `WatchStarts::mark`.
  action list = all {
    listed.mark == NONE,
    listed' = { mark: reads + 1, present: present },
    reads' = reads + 1,
    keepForge,
    inFlight' = inFlight,
    present' = present,
    keepCursor,
  }

  // Models `keep_spaces`.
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

  val neverRewinds: bool = not(rewound)

  val invariants: bool = neverRewinds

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
