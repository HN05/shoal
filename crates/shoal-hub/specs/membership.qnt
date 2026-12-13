// The actions model `join.rs`, `follow.rs` and the link's loop in
// `member.rs`, in `crates/shoal-hub/src/member`, on the machine, and
// `accept.rs` and `answers.rs` in `crates/shoal-hub/src` on the hub.

module membershipSteps {
  // Models `ClaimKind::Membership`, `Hub::hold_membership`.
  type Holder = Free | Joining | Leaving | Following | Held

  type Welcome = { member: int, release: int }

  type Join = JoinIdle | WaitsForClaim | WaitsForWelcome | Welcomed(Welcome)

  pure def schema(release: int): int = if (release >= 3) 2 else release

  // Models `follow::reads_state`.
  pure def readsState(schema: int, own: int): bool = schema >= own

  // Models `accept::same_release`.
  pure def takes(member: int, hub: int): bool = member == hub

  // Models `join::joinable`.
  pure def joinable(updated: bool, joined: bool): bool = not(updated) and not(joined)

  // Models `Hub::follow_hub`.
  pure def follows(release: int, own: int): bool = readsState(schema(release), own)

  // Models `Challenged::proves`, `hear_refused`.
  pure def hearsBack(proves: bool, revoked: bool): bool = proves and not(revoked)
}

module membership {
  import membershipSteps.*

  pure val RELEASES = Set(1, 2, 3)

  pure val NO_MEMBER = 0

  type Member = { member: int, revoked: bool }

  // Models `membership::Joined`.
  type Membership = NotJoined | Joined(Member)

  type Leave = LeaveIdle | LeaveWaits | Calling(Member) | Called(Member)

  type Link = Down | Opening(int) | Answering(int) | Served(int)

  type Followed = { release: int, member: int }

  type Follow = NoFollow | Downloading(Followed) | Installing(Followed)

  // Models `Hub::admit`.
  type Admission = NoAdmission | Taken(int) | Registered(int)

  type State = {
    running: int,
    installed: int,
    written: int,
    membership: Membership,
    claim: Holder,
    join: Join,
    leave: Leave,
    link: Link,
    follow: Follow,
    queued: Follow,
    latest: int,
    hub: int,
    recorded: int,
    revoked: Set[int],
    stopDue: Set[int],
    released: Set[int],
    served: Set[int],
    admission: Admission,
    heard: int -> int,
    peak: int,
    ranAs: Set[(int, int)],
  }

  var st: State

  action init = all {
    st' = {
      running: 1,
      installed: 1,
      written: schema(1),
      membership: NotJoined,
      claim: Free,
      join: JoinIdle,
      leave: LeaveIdle,
      link: Down,
      follow: NoFollow,
      queued: NoFollow,
      latest: 0,
      hub: 1,
      recorded: 0,
      revoked: Set(),
      stopDue: Set(),
      released: Set(),
      served: Set(),
      admission: NoAdmission,
      heard: Map(),
      peak: 0,
      ranAs: Set(),
    },
  }

  pure def maxOf(a: int, b: int): int = if (a > b) a else b

  def joined(s: State): bool = match s.membership {
    | Joined(j) => not(j.revoked)
    | NotJoined => false
  }

  def updated(s: State): bool = s.installed != s.running

  // Models `membership::revoked`.
  pure def revokedHere(ms: Membership, m: int): Membership = match ms {
    | Joined(j) => if (j.member == m) Joined({ ...j, revoked: true }) else ms
    | NotJoined => ms
  }

  pure def memberOf(ms: Membership): int = match ms {
    | Joined(j) => j.member
    | NotJoined => NO_MEMBER
  }

  pure def opening(l: Link): int = match l { | Opening(m) => m | _ => NO_MEMBER }
  pure def answering(l: Link): int = match l { | Answering(m) => m | _ => NO_MEMBER }
  pure def served(l: Link): int = match l { | Served(m) => m | _ => NO_MEMBER }
  pure def taken(a: Admission): int = match a { | Taken(m) => m | _ => NO_MEMBER }
  pure def registered(a: Admission): int = match a { | Registered(m) => m | _ => NO_MEMBER }

  pure def welcomed(j: Join): bool = match j { | Welcomed(_) => true | _ => false }
  pure def downloading(f: Follow): bool = match f { | Downloading(_) => true | _ => false }
  pure def installing(f: Follow): bool = match f { | Installing(_) => true | _ => false }
  pure def calling(l: Leave): bool = match l { | Calling(_) => true | _ => false }
  pure def called(l: Leave): bool = match l { | Called(_) => true | _ => false }

  // ---- Joining (`join.rs`)

  action requestJoin = all {
    st.join == JoinIdle,
    st' = { ...st, join: WaitsForClaim },
  }

  // Models `Hub::join_hub`, `ensure_joinable`.
  val mayClaimJoin = st.join == WaitsForClaim and st.claim == Free

  action claimJoin = all {
    mayClaimJoin,
    if (joinable(updated(st), joined(st)))
      st' = { ...st, claim: Joining, join: WaitsForWelcome }
    else
      st' = { ...st, join: JoinIdle },
  }

  // Models `Hub::accept_member`, `join_member`.
  action answerJoin(answered: bool): bool = all {
    st.join == WaitsForWelcome,
    if (not(takes(st.running, st.hub)))
      st' = { ...st, claim: Free, join: JoinIdle }
    else
      st' = { ...st,
        recorded: st.recorded + 1,
        join: if (answered) Welcomed({ member: st.recorded + 1, release: st.hub }) else JoinIdle,
        claim: if (answered) st.claim else Free,
      },
  }

  action failJoin = all {
    st.join == WaitsForWelcome,
    st' = { ...st, claim: Free, join: JoinIdle },
  }

  // Models `save_membership`.
  action saveJoin = all {
    welcomed(st.join),
    st' = match st.join {
      | Welcomed(w) => { ...st,
          membership: Joined({ member: w.member, revoked: false }),
          peak: maxOf(w.release, st.hub),
          claim: Free,
          join: JoinIdle,
        }
      | _ => st
    },
  }

  // ---- Leaving (`Hub::leave_hub`)

  action requestLeave = all {
    st.leave == LeaveIdle,
    st' = { ...st, leave: LeaveWaits },
  }

  action claimLeave = all {
    st.leave == LeaveWaits,
    st.claim == Free,
    st' = match st.membership {
      | NotJoined => { ...st, leave: LeaveIdle }
      | Joined(j) => { ...st, claim: Leaving, leave: Calling(j) }
    },
  }

  // Models `through_hub_as`, `release_member`, `admitted_member`.
  action callLeave(answered: bool): bool = all {
    calling(st.leave),
    st' = match st.leave {
      | Calling(j) =>
        val on = match st.link {
          | Served(l) =>
            if (l != j.member or j.revoked or st.revoked.contains(l)) NO_MEMBER else l
          | _ => NO_MEMBER
        }
        if (on == NO_MEMBER) { ...st, leave: Called(j) }
        else { ...st,
          revoked: st.revoked.union(Set(on)),
          released: st.released.union(Set(on)),
          leave: Called({ member: j.member, revoked: answered }),
        }
      | _ => st
    },
  }

  action forgetLeave = all {
    called(st.leave),
    st' = { ...st, membership: NotJoined, leave: LeaveIdle, claim: Free },
  }

  // ---- The link (`member.rs`)

  // Models `link_attempt`.
  action attempt = all {
    st.link == Down,
    st.admission == NoAdmission,
    joined(st),
    st' = { ...st,
      link: Opening(memberOf(st.membership)),
      ranAs: st.ranAs.union(Set((memberOf(st.membership), st.running))),
    },
  }

  // Models `refuse_version`, `refusal_proof`, `Hub::refused`, `follow_hub_meanwhile`.
  action refuseVersion = all {
    opening(st.link) != NO_MEMBER,
    not(takes(st.running, st.hub)),
    val m = opening(st.link)
    val followed = Downloading({ release: st.hub, member: m })
    val follows_ = follows(st.hub, st.written)
    st' = { ...st,
      link: if (st.revoked.contains(m)) Down else Answering(m),
      follow: if (follows_ and st.follow == NoFollow) followed else st.follow,
      queued: if (follows_ and st.follow != NoFollow) followed else st.queued,
      latest: st.hub,
    },
  }

  // Models `refuse_release`.
  action proveRefused = all {
    answering(st.link) != NO_MEMBER,
    val m = answering(st.link)
    st' = { ...st,
      link: Down,
      heard: if (hearsBack(true, st.revoked.contains(m))) st.heard.put(m, st.running) else st.heard,
    },
  }

  action forgeRefusal(m: int): bool = all {
    m >= 1,
    m <= st.recorded,
    st' = { ...st,
      heard: if (hearsBack(false, st.revoked.contains(m))) st.heard.put(m, 0) else st.heard,
    },
  }

  // Models `claimant`, `take`, `record_revoked`.
  action take = all {
    st.admission == NoAdmission,
    opening(st.link) != NO_MEMBER,
    takes(st.running, st.hub),
    val m = opening(st.link)
    if (st.revoked.contains(m))
      st' = { ...st, link: Down, membership: revokedHere(st.membership, m) }
    else
      st' = { ...st, admission: Taken(m) },
  }

  // Models `register_link`.
  action register = all {
    taken(st.admission) != NO_MEMBER,
    st' = { ...st, admission: Registered(taken(st.admission)) },
  }

  // Models `register_link`, `open_attempt`.
  action recheck = all {
    registered(st.admission) != NO_MEMBER,
    val m = registered(st.admission)
    if (st.revoked.contains(m))
      st' = { ...st,
        admission: NoAdmission,
        link: Down,
        membership: revokedHere(st.membership, m),
      }
    else
      st' = { ...st,
        admission: NoAdmission,
        served: st.served.union(Set(m)),
        link: Served(m),
        latest: 0,
      },
  }

  // Models `link_changed`.
  action linkChanged = all {
    served(st.link) != NO_MEMBER,
    st.membership != Joined({ member: served(st.link), revoked: false }),
    st' = { ...st, link: Down, served: st.served.exclude(Set(served(st.link))) },
  }

  action loseLink = all {
    st.link != Down or st.served != Set() or st.admission != NoAdmission,
    st' = { ...st, link: Down, served: Set(), admission: NoAdmission },
  }

  // ---- Revocation on the hub (`revoke_member`)

  action revoke(m: int): bool = all {
    m >= 1,
    m <= st.recorded,
    not(st.revoked.contains(m)),
    st' = { ...st,
      revoked: st.revoked.union(Set(m)),
      stopDue: st.stopDue.union(Set(m)),
    },
  }

  action stopLinks(m: int): bool = all {
    st.stopDue.contains(m),
    st' = { ...st,
      stopDue: st.stopDue.exclude(Set(m)),
      served: st.served.exclude(Set(m)),
      link: if (st.link == Served(m)) Down else st.link,
    },
  }


  // Models `follow::still_follows`.
  pure def stillFollows(ms: Membership, f: Followed): bool =
    ms == Joined({ member: f.member, revoked: false })

  // Models `install_hub_version`.
  action holdFollow = all {
    st.claim == Free,
    st' = match st.follow {
      | Downloading(f) => { ...st, claim: Following, follow: Installing(f) }
      | _ => st
    },
    downloading(st.follow),
  }

  action installFollowed = all {
    installing(st.follow),
    st' = match st.follow {
      | Installing(f) => { ...st,
          installed:
            if (stillFollows(st.membership, f) and st.latest == f.release) f.release
            else st.installed,
          follow: st.queued,
          queued: NoFollow,
          claim: Free,
        }
      | _ => st
    },
  }

  action failFollow = all {
    downloading(st.follow),
    st' = { ...st, follow: st.queued, queued: NoFollow },
  }

  action restartHub(r: int): bool = all {
    st' = { ...st,
      hub: r,
      peak: maxOf(st.peak, r),
      served: Set(),
      stopDue: Set(),
      admission: NoAdmission,
      link: Down,
    },
  }

  action restartMachine = all {
    st' = { ...st,
      running: st.installed,
      written: maxOf(st.written, schema(st.installed)),
      claim: Free,
      join: JoinIdle,
      leave: LeaveIdle,
      link: Down,
      follow: NoFollow,
      queued: NoFollow,
      latest: 0,
      served: Set(),
      admission: NoAdmission,
    },
  }

  action step = {
    nondet r = RELEASES.oneOf()
    nondet m = 1.to(maxOf(st.recorded, 1)).oneOf()
    nondet answered = Bool.oneOf()
    any {
      requestJoin,
      claimJoin,
      answerJoin(answered),
      failJoin,
      saveJoin,
      requestLeave,
      claimLeave,
      callLeave(answered),
      forgetLeave,
      attempt,
      refuseVersion,
      proveRefused,
      forgeRefusal(m),
      take,
      register,
      recheck,
      linkChanged,
      loseLink,
      revoke(m),
      stopLinks(m),
      holdFollow,
      installFollowed,
      failFollow,
      restartHub(r),
      restartMachine,
    }
  }



  val oneHolder = and {
    (st.join == WaitsForWelcome or welcomed(st.join)) implies st.claim == Joining,
    (calling(st.leave) or called(st.leave)) implies st.claim == Leaving,
    installing(st.follow) implies st.claim == Following,
  }

  val revokedByTheHub = match st.membership {
    | Joined(j) => j.revoked implies st.revoked.contains(j.member)
    | NotJoined => true
  }

  val memberRecorded = match st.membership {
    | Joined(j) => j.member >= 1 and j.member <= st.recorded
    | NotJoined => true
  }

  val noLinkPastItsRevocation = st.served.forall(m =>
    st.revoked.contains(m) implies (st.stopDue.contains(m) or st.released.contains(m)))

  val leaveReportsTheHub = match st.leave {
    | Called(j) => j.revoked implies st.revoked.contains(j.member)
    | _ => true
  }

  val readsItsState = readsState(schema(st.installed), st.written)

  val joinedNeverPastItsHub =
    joined(st) implies (st.installed <= st.peak and st.running <= st.peak)

  val heardOnlyTheMachine =
    st.heard.keys().forall(m => st.ranAs.contains((m, st.heard.get(m))))

  val servedFollowsNothing = served(st.link) != NO_MEMBER implies st.latest == 0

  val invariants = and {
    heardOnlyTheMachine,
    servedFollowsNothing,
    joinedNeverPastItsHub,
    oneHolder,
    revokedByTheHub,
    memberRecorded,
    noLinkPastItsRevocation,
    leaveReportsTheHub,
    readsItsState,
  }


  run joins = requestJoin.then(claimJoin).then(answerJoin(true)).then(saveJoin)

  run leaves = requestLeave.then(claimLeave).then(callLeave(true)).then(forgetLeave)

  run connects = attempt.then(take).then(register).then(recheck)

  run followsTheHub = refuseVersion.then(holdFollow).then(installFollowed).then(restartMachine)

  run aJoinedMachineFollowsTheHubTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(followsTheHub)
      .then(connects)
      .expect(st.link == Served(1) and st.running == 2 and invariants)

  run aFollowOfAnEarlierMembershipInstallsNothingTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(refuseVersion)
      .then(leaves)
      .then(restartHub(1))
      .then(joins)
      .then(holdFollow)
      .then(installFollowed)
      .expect(st.installed == 1 and invariants)

  run aFollowBeforeAWelcomeInstallsNothingTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(refuseVersion)
      .then(restartHub(1))
      .then(connects)
      .then(holdFollow)
      .then(installFollowed)
      .expect(st.installed == 1 and st.link == Served(1) and invariants)

  run anInstallBeforeAWelcomeStaysTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(followsTheHub)
      .then(connects)
      .then(restartHub(3))
      .then(attempt)
      .then(refuseVersion)
      .then(holdFollow)
      .then(installFollowed)
      .then(restartHub(2))
      .then(connects)
      .expect(st.link == Served(1) and st.installed == 3 and st.running == 2 and invariants)

  run anUnreadableReleaseSupersedesTheFollowTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(followsTheHub)
      .then(connects)
      .then(restartHub(3))
      .then(attempt)
      .then(refuseVersion)
      .then(restartHub(1))
      .then(attempt)
      .then(refuseVersion)
      .then(holdFollow)
      .then(installFollowed)
      .expect(st.installed == 2 and invariants)

  run aSupersededFollowInstallsNothingTest =
    init
      .then(joins)
      .then(restartHub(3))
      .then(attempt)
      .then(refuseVersion)
      .then(restartHub(2))
      .then(attempt)
      .then(refuseVersion)
      .then(holdFollow)
      .then(installFollowed)
      .expect(st.installed == 1 and invariants)
      .then(holdFollow)
      .then(installFollowed)
      .expect(st.installed == 2 and invariants)

  run aLeaveCallsTheHubOnlyAsItsMemberTest =
    init
      .then(joins)
      .then(attempt)
      .then(leaves)
      .then(joins)
      .then(take)
      .then(register)
      .then(recheck)
      .expect(st.link == Served(1) and st.membership == Joined({ member: 2, revoked: false }))
      .then(requestLeave)
      .then(claimLeave)
      .then(callLeave(true))
      .expect(st.leave == Called({ member: 2, revoked: false }) and invariants)

  run aRevocationDuringAdmissionRefusesTheLinkTest =
    init
      .then(joins)
      .then(attempt)
      .then(take)
      .then(revoke(1))
      .then(stopLinks(1))
      .then(register)
      .then(recheck)
      .expect(st.served == Set() and st.membership == Joined({ member: 1, revoked: true }))

  run aLateRevocationLeavesALaterMembershipTest =
    init
      .then(joins)
      .then(revoke(1))
      .then(stopLinks(1))
      .then(attempt)
      .then(leaves)
      .then(joins)
      .then(take)
      .expect(st.membership == Joined({ member: 2, revoked: false }))

  run aMachineFollowsTheHubBackOnlyWhereItReadsItsStateTest =
    init
      .then(joins)
      .then(restartHub(3))
      .then(attempt)
      .then(followsTheHub)
      .then(restartHub(2))
      .then(attempt)
      .then(followsTheHub)
      .expect(st.running == 2)
      .then(restartHub(1))
      .then(attempt)
      .then(refuseVersion)
      .expect(st.follow == NoFollow and invariants)

  run aRefusedMachineThatProvesItsKeyIsHeardTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(refuseVersion)
      .then(proveRefused)
      .expect(st.heard == Map(1 -> 1) and st.link == Down and invariants)

  run aForgedRefusalChangesNothingTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(forgeRefusal(1))
      .expect(st.heard == Map() and invariants)

  run aRevocationBeforeTheProofLeavesTheMemberUnheardTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(refuseVersion)
      .then(revoke(1))
      .then(proveRefused)
      .expect(st.heard == Map() and invariants)
}
