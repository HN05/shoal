// The actions model `sending/decide.rs` on a machine and `kept/decide.rs`
// on the hub, both in `crates/shoal-hub/src/packages`.

module packageSteps {
  type Send = Current | Changed | Sending | Retrying

  type KeptState = Kept | HandedOver

  // Models `Event::Looked`.
  pure def looked(state: Send, isClaimed: bool, isSent: bool): Send =
    if (state == Sending and isClaimed) Sending
    else if (isSent) Current
    else if (state == Retrying) Retrying
    else Changed

  pure def keepsListed(by: str, owner: str): bool = by == owner

  pure def keepsRetired(by: str, retired: str): bool = by != retired

  pure def arrivedState(by: str, state: KeptState, from: str, handedOver: bool): KeptState =
    if (handedOver or (by == from and state == HandedOver)) HandedOver else Kept
}

module packages {
  import packageSteps.*

  pure val MACHINES = Set("laptop", "desk")
  pure val NONE = ""
  pure val LAST = 3
  pure val UNSENT = -1

  type Upload = { from: str, copy: int, version: int, handedOver: bool }

  type Reply = { machine: str, copy: int, version: int, kept: bool }

  var copies: str -> bool
  var gained: str -> int
  var version: str -> int
  var send: str -> Send
  var sent: str -> int
  var claimed: str -> bool
  var uploads: Set[Upload]
  var replies: Set[Reply]
  var listed: str
  var revoked: Set[str]
  var keptBy: str
  var keptVersion: int
  var keptState: KeptState

  action init = all {
    copies' = MACHINES.mapBy(m => m == "laptop"),
    gained' = MACHINES.mapBy(_ => 0),
    version' = MACHINES.mapBy(_ => 0),
    send' = MACHINES.mapBy(_ => Current),
    sent' = MACHINES.mapBy(_ => UNSENT),
    claimed' = MACHINES.mapBy(_ => false),
    uploads' = Set(),
    replies' = Set(),
    listed' = "laptop",
    revoked' = Set(),
    keptBy' = NONE,
    keptVersion' = 0,
    keptState' = Kept,
  }

  // ---- The sending machine (`sending/decide.rs`)

  action change(m: str): bool = all {
    copies.get(m),
    version.get(m) < LAST,
    version' = version.set(m, version.get(m) + 1),
    copies' = copies, gained' = gained, send' = send, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies, listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  action look(m: str): bool = all {
    copies.get(m),
    send' = send.set(m, looked(send.get(m), claimed.get(m), sent.get(m) == version.get(m))),
    copies' = copies, gained' = gained, version' = version, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies, listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Event::Began`.
  action begin(m: str, handedOver: bool): bool = all {
    copies.get(m),
    not(claimed.get(m)),
    handedOver or send.get(m) == Changed or send.get(m) == Retrying,
    send' = send.set(m, Sending),
    claimed' = claimed.set(m, true),
    uploads' = uploads.union(Set({
      from: m, copy: gained.get(m), version: version.get(m), handedOver: handedOver,
    })),
    copies' = copies, gained' = gained, version' = version, sent' = sent, replies' = replies,
    listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Event::Kept`, `Event::Failed`, `states::end`.
  action replied(r: Reply): bool = all {
    replies.contains(r),
    val own = copies.get(r.machine) and gained.get(r.machine) == r.copy
    all {
      send' = if (not(own)) send
        else send.set(r.machine,
          if (r.kept) Current else if (send.get(r.machine) == Sending) Retrying else send.get(r.machine)),
      sent' = if (own and r.kept) sent.set(r.machine, r.version) else sent,
    },
    claimed' = claimed.set(r.machine, false),
    replies' = replies.exclude(Set(r)),
    copies' = copies, gained' = gained, version' = version, uploads' = uploads,
    listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  action linkDrops(u: Upload): bool = all {
    uploads.contains(u),
    uploads' = uploads.exclude(Set(u)),
    replies' = replies.union(Set({ machine: u.from, copy: u.copy, version: u.version, kept: false })),
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent, claimed' = claimed,
    listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  action restarts(m: str): bool = all {
    claimed' = claimed.set(m, false),
    uploads' = uploads.filter(u => u.from != m),
    replies' = replies.filter(r => r.machine != m),
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent,
    listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Event::Lacking`.
  action lacking(m: str): bool = all {
    listed == m,
    keptBy != m,
    sent' = sent.set(m, UNSENT),
    send' = send.set(m, if (send.get(m) == Current) Changed else send.get(m)),
    copies' = copies, gained' = gained, version' = version, claimed' = claimed,
    uploads' = uploads, replies' = replies, listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  // ---- The hub (`kept/decide.rs`)

  action arrives(u: Upload): bool = all {
    uploads.contains(u),
    val accepted = listed == u.from and not(revoked.contains(u.from))
      and not(keptBy == u.from and keptVersion > u.version)
    all {
      keptBy' = if (accepted) u.from else keptBy,
      keptVersion' = if (accepted) u.version else keptVersion,
      keptState' = if (accepted) arrivedState(keptBy, keptState, u.from, u.handedOver) else keptState,
      uploads' = uploads.exclude(Set(u)),
      replies' = replies.union(Set({ machine: u.from, copy: u.copy, version: u.version, kept: accepted })),
    },
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent, claimed' = claimed,
    listed' = listed, revoked' = revoked,
  }

  // Models `Change::Listed`.
  action moves(dest: str): bool = all {
    listed != NONE,
    listed != dest,
    // Models `ensure_not_here`.
    not(copies.get(dest)),
    not(revoked.contains(dest)),
    copies' = copies.set(listed, false).set(dest, true),
    gained' = gained.set(dest, gained.get(dest) + 1),
    version' = version.set(dest, version.get(listed)),
    send' = send.set(listed, Current).set(dest, Changed),
    sent' = sent.set(listed, UNSENT).set(dest, UNSENT),
    listed' = dest,
    keptBy' = if (keepsListed(keptBy, dest)) keptBy else NONE,
    claimed' = claimed, uploads' = uploads, replies' = replies, revoked' = revoked,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `record_takeover`.
  def mayTakeOver(dest: str): bool = and {
    keptBy != NONE,
    keptBy == listed,
    dest != listed,
    not(copies.get(dest)),
    uploads.forall(u => u.from != listed),
  }

  action takesOver(dest: str): bool = all {
    mayTakeOver(dest),
    not(revoked.contains(dest)),
    copies' = copies.set(dest, true),
    gained' = gained.set(dest, gained.get(dest) + 1),
    version' = version.set(dest, keptVersion),
    send' = send.set(dest, Changed),
    sent' = sent.set(dest, UNSENT),
    listed' = dest,
    keptBy' = if (keepsListed(keptBy, dest)) keptBy else NONE,
    claimed' = claimed, uploads' = uploads, replies' = replies, revoked' = revoked,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Change::Retired`.
  action retires(m: str): bool = all {
    copies.get(m),
    listed != m,
    copies' = copies.set(m, false),
    gained' = gained,
    keptBy' = if (keepsRetired(keptBy, m)) keptBy else NONE,
    version' = version, send' = send, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies, listed' = listed, revoked' = revoked,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Change::Listed`.
  action ends: bool = all {
    listed != NONE,
    copies' = copies.set(listed, false),
    gained' = gained,
    listed' = NONE,
    keptBy' = if (keepsListed(keptBy, NONE)) keptBy else NONE,
    version' = version, send' = send, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies, revoked' = revoked,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Change::Revoked`.
  action revokes(m: str): bool = all {
    not(revoked.contains(m)),
    revoked' = revoked.union(Set(m)),
    listed' = if (listed == m) NONE else listed,
    keptBy' = if (keptBy == m) NONE else keptBy,
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // Models `Change::NotAtRisk`.
  action notAtRisk(m: str, outOfRisk: bool): bool = all {
    keptBy' = if (keptBy == m and outOfRisk and keptState == Kept) NONE else keptBy,
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies, listed' = listed, revoked' = revoked,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  action step = any {
    nondet m = MACHINES.oneOf()
    any {
      change(m),
      look(m),
      nondet handedOver = Bool.oneOf()
      begin(m, handedOver),
      restarts(m),
      lacking(m),
      moves(m),
      takesOver(m),
      retires(m),
      revokes(m),
      nondet outOfRisk = Bool.oneOf()
      notAtRisk(m, outOfRisk),
    },
    nondet u = uploads.oneOf()
    any { arrives(u), linkDrops(u) },
    nondet r = replies.oneOf()
    replied(r),
    ends,
  }


  val noPackageOutlivesItsListing = keptBy != NONE implies keptBy == listed

  val anUploadIsRecordedFirst = uploads.forall(u =>
    (copies.get(u.from) and gained.get(u.from) == u.copy) implies send.get(u.from) == Sending)

  val oneUploadAtATime = MACHINES.forall(m =>
    uploads.filter(u => u.from == m).size() <= 1
      and (uploads.exists(u => u.from == m) implies claimed.get(m)))

  val sentIsNeverAhead = MACHINES.forall(m => sent.get(m) <= version.get(m))

  val invariants = and {
    noPackageOutlivesItsListing,
    anUploadIsRecordedFirst,
    oneUploadAtATime,
    sentIsNeverAhead,
  }


  run aPackageGoesWhenItsSpaceMovesTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .expect(keptBy == "laptop")
      .then(moves("desk"))
      .expect(keptBy == NONE and invariants)

  run aPackageGoesWhenItsSpaceIsTakenOverTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .then(takesOver("desk"))
      .expect(keptBy == NONE and listed == "desk")
      .then(begin("desk", false))
      .then(arrives({ from: "desk", copy: 1, version: 1, handedOver: false }))
      .expect(keptBy == "desk")
      .then(retires("laptop"))
      .expect(keptBy == "desk" and invariants)

  run aCutOffSendGoesAgainTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(restarts("laptop"))
      .expect(send.get("laptop") == Sending and not(claimed.get("laptop")))
      .then(look("laptop"))
      .expect(send.get("laptop") == Changed)
      .then(begin("laptop", false))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .then(replied({ machine: "laptop", copy: 0, version: 1, kept: true }))
      .expect(send.get("laptop") == Current and sent.get("laptop") == 1)

  run aFailedSendRetriesAndAHandOverStaysTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(linkDrops({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .then(replied({ machine: "laptop", copy: 0, version: 1, kept: false }))
      .expect(send.get("laptop") == Retrying)
      .then(begin("laptop", false))
      .then(moves("desk"))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .expect(keptBy == NONE)
      .then(begin("desk", true))
      .then(arrives({ from: "desk", copy: 1, version: 1, handedOver: true }))
      .then(notAtRisk("desk", true))
      .expect(keptBy == "desk" and keptState == HandedOver and invariants)

  run aTakeoverWaitsForItsMachinesUploadsToDropTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .then(replied({ machine: "laptop", copy: 0, version: 1, kept: true }))
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .expect(not(mayTakeOver("desk")))
      .then(linkDrops({ from: "laptop", copy: 0, version: 2, handedOver: false }))
      .then(takesOver("desk"))
      .then(retires("laptop"))
      .then(moves("laptop"))
      .expect(uploads == Set() and invariants)

  run aRetiredCopysSendLeavesTheCopyThatCameBackTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .then(replied({ machine: "laptop", copy: 0, version: 1, kept: true }))
      .then(takesOver("desk"))
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(retires("laptop"))
      .then(moves("laptop"))
      .then(arrives({ from: "laptop", copy: 0, version: 2, handedOver: false }))
      .then(replied({ machine: "laptop", copy: 0, version: 2, kept: true }))
      .expect(sent.get("laptop") == UNSENT and send.get("laptop") == Changed and invariants)
}
