// A machine's membership of the hub, its link and its following of the
// hub's release, as docs/design/hub.md (The link, Versions, Claims)
// describes them: the machine's record of its membership, the claim that
// orders its joins and leaves, its link and the hub's admission of it, and
// the release each side runs. Each action names the code it models: on the
// machine `join.rs`, `follow.rs` and the link's loop in `member.rs`, in
// `crates/shoal-hub/src/member`; on the hub `accept.rs` and `answers.rs` in
// `crates/shoal-hub/src`.
//
// Every step that waits on the other side is an action of its own, and the
// hub's half of a call may happen without its answer reaching the machine,
// so the simulator tries each restart and lost answer between them.

// The closed sets of a membership's states and the decisions over them,
// which the updates spec imports.
module membershipSteps {
  // Who holds the membership claim (`ClaimKind::Membership`): a join, a
  // leave, the install that follows the hub's release, or another caller of
  // `Hub::hold_membership`, such as the automatic update.
  type Holder = Free | Joining | Leaving | Following | Held

  // The member a join's welcome names, and the release the hub ran then.
  type Welcome = { member: int, release: int }

  // Where a `shoal network join` request stands.
  type Join = JoinIdle | WaitsForClaim | WaitsForWelcome | Welcomed(Welcome)

  // The state version each release writes, which any migration raises:
  // release 3 migrates nothing.
  pure def schema(release: int): int = if (release >= 3) 2 else release

  // `follow::reads_state`: an older release cannot start on state a newer
  // one migrated past it.
  pure def readsState(schema: int, own: int): bool = schema >= own

  // `accept::same_release`: the hub takes only its own release.
  pure def takes(member: int, hub: int): bool = member == hub

  // `join::joinable`: a join refuses a machine that joined and was
  // not revoked, or whose binary an update replaced.
  pure def joinable(updated: bool, joined: bool): bool = not(updated) and not(joined)

  // `Hub::follow_hub`: a machine whose state is at version `own` installs
  // the hub's `release` only where that release reads its state.
  pure def follows(release: int, own: int): bool = readsState(schema(release), own)

  // `Challenged::proves` and `hear_refused`: the hub hears back from a
  // member refused for its version once its proof of its key checks,
  // unless the hub revoked it since its refusal.
  pure def hearsBack(proves: bool, revoked: bool): bool = proves and not(revoked)
}

module membership {
  import membershipSteps.*

  pure val RELEASES = Set(1, 2, 3)

  // No member: the hub numbers its members from 1.
  pure val NO_MEMBER = 0

  // A member the machine joined as, and whether it recorded the hub's
  // revocation of it.
  type Member = { member: int, revoked: bool }

  // The machine's record of its membership (`membership::Joined`).
  type Membership = NotJoined | Joined(Member)

  // Where a `shoal network leave` request stands: the membership it read under
  // its claim, and once it called the hub, the revocation it reports.
  type Leave = LeaveIdle | LeaveWaits | Calling(Member) | Called(Member)

  // The machine's link to the hub: down, opening as a member, answering
  // the challenge of the hub's refusal of its version, or open.
  type Link = Down | Opening(int) | Answering(int) | Served(int)

  // The hub's release a follow downloads, for the member the hub refused.
  type Followed = { release: int, member: int }

  // Following the hub's release, in the background of the link's loop:
  // the download, then the install under the membership's claim.
  type Follow = NoFollow | Downloading(Followed) | Installing(Followed)

  // The hub's admission of a link (`Hub::admit`): the member it took, then
  // the link it registered.
  type Admission = NoAdmission | Taken(int) | Registered(int)

  type State = {
    // ---- The machine
    // The release its daemon runs, the one its binary's path holds, and
    // the state version its store holds.
    running: int,
    installed: int,
    written: int,
    membership: Membership,
    claim: Holder,
    join: Join,
    leave: Leave,
    link: Link,
    // The follow that runs, the one that waits for it, as a later
    // refusal's does, and the release the machine last took to follow
    // (`Followed`), none once a link opened since.
    follow: Follow,
    queued: Follow,
    latest: int,
    // ---- The hub
    // The release it runs.
    hub: int,
    // The members it recorded, numbered 1 to `recorded`, and those it
    // revoked.
    recorded: int,
    revoked: Set[int],
    // The revocations whose end of the member's links has yet to run.
    stopDue: Set[int],
    // The members a leave's own call revoked, whose link the machine
    // closes.
    released: Set[int],
    // The members whose link it serves.
    served: Set[int],
    admission: Admission,
    // The release it records each member runs, from a refusal of its
    // version it proved its key in answer to.
    heard: int -> int,
    // ---- What the invariants read
    // The newest release the hub ran since it welcomed the machine's
    // membership.
    peak: int,
    // Each member and release the machine opened a link as.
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

  // Whether the machine is a member the hub has not revoked, as it records
  // it.
  def joined(s: State): bool = match s.membership {
    | Joined(j) => not(j.revoked)
    | NotJoined => false
  }

  def updated(s: State): bool = s.installed != s.running

  // `membership::revoked`: the machine records the hub's revocation of
  // `m`, unless a later join replaced that membership.
  pure def revokedHere(ms: Membership, m: int): Membership = match ms {
    | Joined(j) => if (j.member == m) Joined({ ...j, revoked: true }) else ms
    | NotJoined => ms
  }

  // The member of a membership, none without one.
  pure def memberOf(ms: Membership): int = match ms {
    | Joined(j) => j.member
    | NotJoined => NO_MEMBER
  }

  // The member a link opens as, is open as, or an admission took or
  // registered; none in any other state.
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

  // `shoal network join` reaches the daemon.
  action requestJoin = all {
    st.join == JoinIdle,
    st' = { ...st, join: WaitsForClaim },
  }

  // `Hub::join_hub` takes the claim, and `ensure_joinable` refuses a
  // machine that joined, or whose binary an update replaced.
  val mayClaimJoin = st.join == WaitsForClaim and st.claim == Free

  action claimJoin = all {
    mayClaimJoin,
    if (joinable(updated(st), joined(st)))
      st' = { ...st, claim: Joining, join: WaitsForWelcome }
    else
      st' = { ...st, join: JoinIdle },
  }

  // The hub answers the join's hello (`Hub::accept_member`): it refuses
  // another release, which the join reports, and records a new member for
  // its own (`join_member`). The welcome may be lost, which fails the join
  // and leaves that member on the hub.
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

  // The join's link fails before the hub records anything.
  action failJoin = all {
    st.join == WaitsForWelcome,
    st' = { ...st, claim: Free, join: JoinIdle },
  }

  // `save_membership` records the welcome, replacing any membership, and
  // wakes the link; the claim drops.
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

  // `shoal network leave` reaches the daemon.
  action requestLeave = all {
    st.leave == LeaveIdle,
    st' = { ...st, leave: LeaveWaits },
  }

  // The leave takes the claim and reads the membership, refusing a
  // machine that joined none.
  action claimLeave = all {
    st.leave == LeaveWaits,
    st.claim == Free,
    st' = match st.membership {
      | NotJoined => { ...st, leave: LeaveIdle }
      | Joined(j) => { ...st, claim: Leaving, leave: Calling(j) }
    },
  }

  // The leave calls the hub over the link of the member it leaves as
  // (`through_hub_as`), unless it recorded the hub's revocation. The hub
  // revokes that member (`release_member`), unless it revoked it already
  // (`admitted_member`), and its answer may be lost. A call without such a
  // link fails: a link the loop opened as a member an earlier leave forgot
  // stays open until the link reads the membership again.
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

  // The leave forgets the membership and wakes the link; the claim drops.
  action forgetLeave = all {
    called(st.leave),
    st' = { ...st, membership: NotJoined, leave: LeaveIdle, claim: Free },
  }

  // ---- The link (`member.rs`)

  // `link_attempt`: a machine whose membership stands opens a link as its
  // member, while a follow may run.
  action attempt = all {
    st.link == Down,
    st.admission == NoAdmission,
    joined(st),
    st' = { ...st,
      link: Opening(memberOf(st.membership)),
      ranAs: st.ranAs.union(Set((memberOf(st.membership), st.running))),
    },
  }

  // The hub refuses a link of another release with its own, signed
  // (`refuse_version`), and challenges a member it has not revoked to prove
  // its key, which the machine answers (`refusal_proof`). The machine
  // follows the hub in the background (`Hub::refused`,
  // `follow_hub_meanwhile`): it takes the hub's release as the latest it
  // follows, whether it reads its state or not, and downloads it where it
  // does, after any follow that runs.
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

  // The machine's proof of its key reaches the hub (`refuse_release`),
  // which closes the link.
  action proveRefused = all {
    answering(st.link) != NO_MEMBER,
    val m = answering(st.link)
    st' = { ...st,
      link: Down,
      heard: if (hearsBack(true, st.revoked.contains(m))) st.heard.put(m, st.running) else st.heard,
    },
  }

  // Anyone who reaches the listener claims to be member `m` of another
  // release, and answers the hub's challenge with no proof that checks.
  action forgeRefusal(m: int): bool = all {
    m >= 1,
    m <= st.recorded,
    st' = { ...st,
      heard: if (hearsBack(false, st.revoked.contains(m))) st.heard.put(m, 0) else st.heard,
    },
  }

  // `claimant` and `take`: the hub refuses a member it revoked, sealed,
  // which the machine records (`record_revoked`), and otherwise takes it.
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

  // `register_link` registers the member's link.
  action register = all {
    taken(st.admission) != NO_MEMBER,
    st' = { ...st, admission: Registered(taken(st.admission)) },
  }

  // `register_link` then reads the member's record again: a revocation
  // since `take` refuses it, sealed. Otherwise the hub welcomes the member,
  // and the machine serves the link (`open_attempt`). A revocation's end of
  // the links stops a registered link too, which a revocation recorded
  // first refuses here anyway.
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

  // `link_changed`: a join, a leave or a recorded revocation wakes the
  // link, which ends once its member's membership no longer stands.
  action linkChanged = all {
    served(st.link) != NO_MEMBER,
    st.membership != Joined({ member: served(st.link), revoked: false }),
    st' = { ...st, link: Down, served: st.served.exclude(Set(served(st.link))) },
  }

  // The link drops, while it opens or once it is open, and both sides see
  // it end.
  action loseLink = all {
    st.link != Down or st.served != Set() or st.admission != NoAdmission,
    st' = { ...st, link: Down, served: Set(), admission: NoAdmission },
  }

  // ---- Revocation on the hub (`revoke_member`)

  // `shoal network revoke` records the revocation of member `m`.
  action revoke(m: int): bool = all {
    m >= 1,
    m <= st.recorded,
    not(st.revoked.contains(m)),
    st' = { ...st,
      revoked: st.revoked.union(Set(m)),
      stopDue: st.stopDue.union(Set(m)),
    },
  }

  // The revocation then ends the member's links.
  action stopLinks(m: int): bool = all {
    st.stopDue.contains(m),
    st' = { ...st,
      stopDue: st.stopDue.exclude(Set(m)),
      served: st.served.exclude(Set(m)),
      link: if (st.link == Served(m)) Down else st.link,
    },
  }

  // ---- Releases

  // `follow::still_follows`: the machine is still the member whose link
  // the hub refused.
  pure def stillFollows(ms: Membership, f: Followed): bool =
    ms == Joined({ member: f.member, revoked: false })

  // `install_hub_version` holds the membership once the release is
  // downloaded.
  action holdFollow = all {
    st.claim == Free,
    st' = match st.follow {
      | Downloading(f) => { ...st, claim: Following, follow: Installing(f) }
      | _ => st
    },
    downloading(st.follow),
  }

  // It installs the release under the hold while the machine is still
  // that member and the release is the latest it took to follow: a join
  // or leave since the hub refused the link, a later refusal or a link
  // that opened since leaves it uninstalled. The follow that waited runs
  // next.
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

  // The follow's download fails, and the follow that waited runs next.
  action failFollow = all {
    downloading(st.follow),
    st' = { ...st, follow: st.queued, queued: NoFollow },
  }

  // The hub's daemon restarts on release `r`: `shoal update` on the hub
  // or a machine joined to it, which may install an older release. Every
  // link and admission ends.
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

  // The machine's daemon restarts, on a crash or onto a replaced binary
  // (`auto_update`): it runs the binary installed and migrates its state to
  // that release's. Startup releases the claims of the earlier run, whose
  // operations and link end.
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

  // ---- Invariants


  // The membership claim has one holder: each operation past its claim
  // holds it.
  val oneHolder = and {
    (st.join == WaitsForWelcome or welcomed(st.join)) implies st.claim == Joining,
    (calling(st.leave) or called(st.leave)) implies st.claim == Leaving,
    installing(st.follow) implies st.claim == Following,
  }

  // The machine records only a revocation the hub made: a revocation counts
  // only when it arrives sealed.
  val revokedByTheHub = match st.membership {
    | Joined(j) => j.revoked implies st.revoked.contains(j.member)
    | NotJoined => true
  }

  // The machine's membership names a member the hub recorded.
  val memberRecorded = match st.membership {
    | Joined(j) => j.member >= 1 and j.member <= st.recorded
    | NotJoined => true
  }

  // The hub serves no link of a member it revoked once the revocation ended
  // its links, but the one a leave's own call came on, which the machine
  // closes: a revocation never races an admission.
  val noLinkPastItsRevocation = st.served.forall(m =>
    st.revoked.contains(m) implies (st.stopDue.contains(m) or st.released.contains(m)))

  // A leave reports the membership revoked only where the hub revoked it.
  val leaveReportsTheHub = match st.leave {
    | Called(j) => j.revoked implies st.revoked.contains(j.member)
    | _ => true
  }

  // The machine never installs a release too old to read its state.
  val readsItsState = readsState(schema(st.installed), st.written)

  // A joined machine never takes a release past every one its hub ran
  // since it welcomed it: that release would migrate its state past what
  // the hub's reads. The hub's update to an older release leaves a machine
  // past it, which the hub's refusal then tells the user of.
  val joinedNeverPastItsHub =
    joined(st) implies (st.installed <= st.peak and st.running <= st.peak)

  // The hub records a member's release only as the machine that holds its
  // key ran it: a refusal counts only with a proof that checks.
  val heardOnlyTheMachine =
    st.heard.keys().forall(m => st.ranAs.contains((m, st.heard.get(m))))

  // While the hub serves the machine, no follow under way installs: each
  // installs only the latest release the machine took to follow, which
  // the welcome forgot. A release installed before the welcome stays.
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

  // ---- Scenarios

  // The machine joins the hub, as `shoal network join` does when the hub
  // answers.
  run joins = requestJoin.then(claimJoin).then(answerJoin(true)).then(saveJoin)

  // The machine leaves the hub, as `shoal network leave` does.
  run leaves = requestLeave.then(claimLeave).then(callLeave(true)).then(forgetLeave)

  // The machine opens its link, which the hub admits.
  run connects = attempt.then(take).then(register).then(recheck)

  // The machine follows the hub's release and restarts on it.
  run followsTheHub = refuseVersion.then(holdFollow).then(installFollowed).then(restartMachine)

  // A joined machine follows the hub to its new release, and connects once
  // its daemon restarts on it.
  run aJoinedMachineFollowsTheHubTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(followsTheHub)
      .then(connects)
      .expect(st.link == Served(1) and st.running == 2 and invariants)

  // A follow whose download outlived the membership it followed for
  // installs nothing. Here the machine left and joined again once the hub
  // went back to an older release, which the follow's release would have
  // passed.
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

  // #5169: a follow that began before the hub went back to the machine's
  // release, and so welcomed its link, installs nothing over it.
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

  // A release a follow installed before the hub went back to the machine's
  // running release stays installed once the hub welcomes the link.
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

  // #5169: a refusal for a release the machine cannot read supersedes the
  // follow under way too, which installs nothing.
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

  // #5169: a follow that a later refusal superseded installs nothing, and
  // the later one installs its release.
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

  // A leave reads the membership of a later join while the link the loop
  // opened as the earlier member is still open. It calls the hub only as
  // its own member, so it reports no revocation the hub did not make.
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

  // A revocation between the hub's take of a member and its welcome
  // refuses the link, sealed, which the machine records.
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

  // The hub's revocation of an earlier membership, arriving after a later
  // join, leaves the later membership standing.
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

  // A machine follows the hub back to an older release only where that
  // release reads its state.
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

  // A machine of another release that proves its key in answer to the
  // hub's refusal is heard back from, with the release it runs.
  run aRefusedMachineThatProvesItsKeyIsHeardTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(attempt)
      .then(refuseVersion)
      .then(proveRefused)
      .expect(st.heard == Map(1 -> 1) and st.link == Down and invariants)

  // A refusal of someone claiming to be a member, without its proof,
  // changes no record.
  run aForgedRefusalChangesNothingTest =
    init
      .then(joins)
      .then(restartHub(2))
      .then(forgeRefusal(1))
      .expect(st.heard == Map() and invariants)

  // A revocation between the hub's refusal and the machine's proof leaves
  // the member unheard.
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
