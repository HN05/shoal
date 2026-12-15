module rex_server {
  type Process = Absent | Starting | Serving | Unreachable
  type State = {
    starter: int,
    lock: bool,
    servers: int,
    process: Process,
    sessions: Set[int],
    viewer: bool,
    generation: int,
    staged: int,
  }
  var s: State

  action init = s' = {
    starter: 0, lock: false, servers: 0, process: Absent,
    sessions: Set(), viewer: false, generation: 0, staged: 1,
  }

  action claim(i) = all {
    s.starter == 0, not(s.lock),
    s' = { ...s, starter: i, lock: true },
  }

  action spawn(i) = all {
    s.starter == i, s.process == Absent,
    s' = { ...s, starter: 0, servers: s.servers + 1, process: Starting, generation: s.staged },
  }

  action restartShoal = s' = { ...s, starter: 0, lock: s.process != Absent }

  action ready = all {
    s.process == Starting or s.process == Unreachable,
    s' = { ...s, process: Serving },
  }

  action loseSocket = all {
    s.process == Serving,
    s' = { ...s, process: Unreachable },
  }

  action session(i, open) = all {
    s.process == Serving,
    s' = { ...s, sessions: if (open) s.sessions.union(Set(i)) else s.sessions.exclude(Set(i)) },
  }

  action view = all {
    s.process == Serving,
    s' = { ...s, viewer: not(s.viewer) },
  }

  action stage = s' = { ...s, staged: 2 }

  action exitEmpty = all {
    s.process != Absent, s.sessions == Set(), not(s.viewer),
    s' = { ...s, process: Absent, lock: false, servers: s.servers - 1 },
  }

  action step = {
    nondet i = Set(1, 2).oneOf()
    any {
      claim(i), spawn(i), restartShoal, ready, loseSocket, session(i, true),
      session(i, false), view, stage, exitEmpty,
    }
  }

  val invariants = and {
    s.servers == (if (s.process == Absent) 0 else 1),
    s.lock == (s.starter != 0 or s.servers == 1),
    s.sessions != Set() implies s.servers == 1,
  }

  run viewerDisconnectKeepsProgramsTest = init
    .then(claim(1)).then(spawn(1)).then(ready).then(session(1, true))
    .then(view).then(stage).then(view).then(loseSocket).then(restartShoal)
    .then(all { assert(s.lock and s.generation == 1 and s.sessions == Set(1)), s' = s })
    .then(ready).then(session(1, false)).then(exitEmpty).then(claim(2)).then(spawn(2))
    .then(all { assert(s.generation == 2), s' = s })
}
