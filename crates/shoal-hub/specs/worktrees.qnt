// The home of each worktree and the replicas other machines have of it.
// `report` models `replace` and `numbering_of` in
// `crates/shoal-hub/src/directory/worktrees.rs`, `makeReplica` models
// `send_replica` in `crates/shoal-spaces/src/replicas/home.rs`, and `deliver`
// and `sweep` model `crates/shoal-spaces/src/replicas/homeless.rs`.
module worktrees {
  pure val MACHINES = Set("m1", "m2", "m3")
  pure val WORKTREES = Set("w1", "w2")

  type Replica = { worktree: str, on: str, home: str }

  type Answer = { homeless: Set[str], homed: Set[str] }

  type State = {
    // The machine each worktree lives on, or "" once it is removed.
    homes: str -> str,
    // Models `worktree_replicas` of every machine.
    replicas: Set[Replica],
    // The replicas with `home_gone` set.
    gone: Set[Replica],
    // Models `hub_worktrees`, without removal records.
    listed: Set[(str, str)],
    // The machines with rows in `hub_worktree_spares`.
    reported: Set[str],
    answering: str -> bool,
    answer: str -> Answer,
    // The homes that lost a worktree at some time.
    dropped: Set[(str, str)],
    // A machine ended a replica whose home never lost the worktree.
    wronged: bool,
  }

  var st: State

  pure val NOTHING: Answer = { homeless: Set(), homed: Set() }

  action init = all {
    st' = {
      homes: Map("w1" -> "m1", "w2" -> "m2"),
      replicas: Set(),
      gone: Set(),
      listed: Set(),
      reported: Set(),
      answering: MACHINES.mapBy(_ => false),
      answer: MACHINES.mapBy(_ => NOTHING),
      dropped: Set(),
      wronged: false,
    },
  }

  pure def homesOf(homes: str -> str, m: str): Set[(str, str)] =
    WORKTREES.filter(w => homes.get(w) == m).map(w => (m, w))

  pure def withHome(s: State, w: str, place: str): State =
    val from = s.homes.get(w)
    { ...s,
      homes: s.homes.set(w, place),
      dropped: if (from == "") s.dropped else s.dropped.union(Set((from, w))),
    }

  // A removal, conversion or, to another machine without a replica, a move.
  action leaveHome(w: str, place: str): bool = all {
    st.homes.get(w) != "",
    st.homes.get(w) != place,
    not(st.replicas.exists(r => r.worktree == w and r.on == place)),
    st' = withHome(st, w, place),
  }

  action restore(w: str, m: str): bool = all {
    st.homes.get(w) == "",
    st.dropped.contains((m, w)),
    not(st.replicas.exists(r => r.worktree == w and r.on == m)),
    st' = { ...st, homes: st.homes.set(w, m) },
  }

  // The home sends the replica only once the hub lists what it has.
  action makeReplica(w: str, on: str): bool = all {
    val home = st.homes.get(w)
    all {
      home != "",
      home != on,
      st.listed.contains((home, w)),
      not(st.replicas.exists(r => r.worktree == w and r.on == on)),
      st' = { ...st, replicas: st.replicas.union(Set({ worktree: w, on: on, home: home })) },
    },
  }

  action release(r: Replica): bool = all {
    st.replicas.contains(r),
    st' = { ...st, replicas: st.replicas.exclude(Set(r)), gone: st.gone.exclude(Set(r)) },
  }

  action report(m: str): bool = all {
    val listed = st.listed.filter(l => l._1 != m).union(homesOf(st.homes, m))
    val reported = st.reported.union(Set(m))
    val mine = st.replicas.filter(r => r.on == m)
    val homed = mine.filter(r => listed.contains((r.home, r.worktree)))
    val homeless = mine.exclude(homed).filter(r => reported.contains(r.home))
    st' = { ...st,
      listed: listed,
      reported: reported,
      answering: st.answering.set(m, true),
      answer: st.answer.set(m, {
        homeless: homeless.map(r => r.worktree),
        homed: homed.map(r => r.worktree),
      }),
    },
  }

  action deliver(m: str): bool = all {
    st.answering.get(m),
    val answer = st.answer.get(m)
    val mine = st.replicas.filter(r => r.on == m)
    val marked = mine.filter(r => answer.homeless.contains(r.worktree))
    val back = mine.filter(r => answer.homed.contains(r.worktree))
    st' = { ...st,
      gone: st.gone.exclude(back).union(marked),
      answering: st.answering.set(m, false),
    },
  }

  action lose(m: str): bool = all {
    st.answering.get(m),
    st' = { ...st, answering: st.answering.set(m, false) },
  }

  // One with work of its own stays, which is a sweep that does nothing.
  action sweep(r: Replica): bool = all {
    st.gone.contains(r),
    st' = { ...st,
      replicas: st.replicas.exclude(Set(r)),
      gone: st.gone.exclude(Set(r)),
      wronged: st.wronged or not(st.dropped.contains((r.home, r.worktree))),
    },
  }

  // A machine that joins another hub, or the hub before it has heard anyone.
  action forgetReports: bool = all {
    st' = { ...st, listed: Set(), reported: Set() },
  }

  action onReplica = {
    nondet r = st.replicas.oneOf()
    any { release(r), sweep(r) }
  }

  action step = any {
    nondet w = WORKTREES.oneOf()
    nondet place = MACHINES.union(Set("")).oneOf()
    any { leaveHome(w, place), restore(w, place), makeReplica(w, place) },
    nondet m = MACHINES.oneOf()
    any { report(m), deliver(m), lose(m) },
    onReplica,
    forgetReports,
  }

  val onlyLostHomesEndReplicas = not(st.wronged)

  val goneReplicasAreThere = st.gone.subseteq(st.replicas)

  val aMachineHasOneCopy = st.replicas.forall(r => and {
    st.homes.get(r.worktree) != r.on,
    st.replicas.filter(o => o.worktree == r.worktree and o.on == r.on).size() == 1,
  })

  val invariants = and {
    onlyLostHomesEndReplicas,
    goneReplicasAreThere,
    aMachineHasOneCopy,
  }

  pure val W1_ON_M2: Replica = { worktree: "w1", on: "m2", home: "m1" }

  run aRemovalAtTheHomeEndsAnOfflineMachinesReplicaTest =
    init
      .then(report("m1")).then(makeReplica("w1", "m2"))
      .then(report("m2")).then(deliver("m2"))
      .then(leaveHome("w1", "")).then(report("m1"))
      .expect(st.replicas.contains(W1_ON_M2))
      .then(report("m2")).then(lose("m2"))
      .then(report("m2")).then(deliver("m2"))
      .then(sweep(W1_ON_M2))
      .expect(st.replicas == Set())

  run aMoveEndsTheOldHomesReplicasTest =
    init
      .then(report("m1")).then(makeReplica("w1", "m2"))
      .then(leaveHome("w1", "m3")).then(report("m3")).then(report("m1"))
      .then(report("m2")).then(deliver("m2"))
      .expect(st.gone == Set(W1_ON_M2))

  run aHubThatHasNotHeardTheHomeEndsNoReplicaTest =
    init
      .then(report("m1")).then(makeReplica("w1", "m2"))
      .then(forgetReports).then(report("m2")).then(deliver("m2"))
      .expect(st.gone == Set())

  run aRestoredHomeKeepsAReplicaThatStayedTest =
    init
      .then(report("m1")).then(makeReplica("w1", "m2"))
      .then(leaveHome("w1", "")).then(report("m1"))
      .then(report("m2")).then(deliver("m2"))
      .expect(st.gone == Set(W1_ON_M2))
      .then(restore("w1", "m1")).then(report("m1"))
      .then(report("m2")).then(deliver("m2"))
      .expect(st.gone == Set() and st.replicas == Set(W1_ON_M2))
}
