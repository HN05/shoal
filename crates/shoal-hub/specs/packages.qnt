// A space's package on the hub, as docs/design/hub.md (Packages on the hub)
// describes it: the state of its sends on each machine that has the space,
// the uploads under way, and the package the hub keeps. Each action names
// the decision it models: `sending/decide.rs` on a machine and
// `kept/decide.rs` on the hub, both in `crates/shoal-hub/src/packages`.

// The closed sets of a package's states and the decisions over them, which
// the composed machines spec imports.
module packageSteps {
  // Where sending the space's packages stands on a machine (`SendState`).
  type Send = Current | Changed | Sending | Retrying

  // How the hub keeps the package (`KeptState`).
  type KeptState = Kept | HandedOver

  // `Event::Looked`: a send under way stays; a copy the hub's package holds
  // is current; any other changed, or still retrying. A send no claim
  // carries out was cut off.
  pure def looked(state: Send, isClaimed: bool, isSent: bool): Send =
    if (state == Sending and isClaimed) Sending
    else if (isSent) Current
    else if (state == Retrying) Retrying
    else Changed

  // `keeps`: whether the hub keeps the package once the directory lists the
  // space under `owner`, its machine retired or was revoked, or reported it
  // is out of risk.
  pure def keepsListed(by: str, owner: str): bool = by == owner

  pure def keepsRetired(by: str, retired: str): bool = by != retired

  // `arrived`: the state a package of machine `from` takes in place of the
  // one machine `by` sent, in `state`. A hand-over's package, and the later
  // ones of the same machine, stay handed over.
  pure def arrivedState(by: str, state: KeptState, from: str, handedOver: bool): KeptState =
    if (handedOver or (by == from and state == HandedOver)) HandedOver else Kept
}

module packages {
  import packageSteps.*

  pure val MACHINES = Set("laptop", "desk")
  // No machine: the space ended, or the hub keeps no package.
  pure val NONE = ""
  // The most changes a run makes to a copy, which bounds the state space.
  pure val LAST = 3
  // No package of the space reached the hub.
  pure val UNSENT = -1

  // An upload under way: the machine that sends it, which of that
  // machine's copies it began on, the version it holds and whether a
  // hand-over sends it.
  type Upload = { from: str, copy: int, version: int, handedOver: bool }

  // What a machine learns of its upload: kept whole, or failed, with the
  // copy whose sends the upload began on.
  type Reply = { machine: str, copy: int, version: int, kept: bool }

  // Each machine's copy of the space: whether it has one, how many copies
  // it gained, and its version.
  var copies: str -> bool
  var gained: str -> int
  var version: str -> int
  // Each machine's sends: their state, the version the last package that
  // reached the hub holds, and whether a claim of the daemon's run carries
  // out a send.
  var send: str -> Send
  var sent: str -> int
  var claimed: str -> bool
  var uploads: Set[Upload]
  var replies: Set[Reply]
  // The machine the hub's directory lists the space under, and those the
  // hub revoked.
  var listed: str
  var revoked: Set[str]
  // The package the hub keeps: its machine, version and state.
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

  // The space changes on a machine that has it.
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

  // `Event::Began`, recorded with the upload's claim before its stream
  // starts. A look found the space changed, or a hand-over or a sleep sends
  // its final package whatever its state, once no other upload of it runs.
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

  // `Event::Kept` or `Event::Failed` as the reply arrives, on the copy
  // whose sends began the upload (`states::end`). A copy that left the
  // machine took its sends with it, and one that came back has others. The
  // claim goes with the send.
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

  // The link drops under an upload, which fails.
  action linkDrops(u: Upload): bool = all {
    uploads.contains(u),
    uploads' = uploads.exclude(Set(u)),
    replies' = replies.union(Set({ machine: u.from, copy: u.copy, version: u.version, kept: false })),
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent, claimed' = claimed,
    listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  // The machine's daemon restarts: startup releases its claims, and its
  // uploads and the replies to them are lost. What its store recorded stays.
  action restarts(m: str): bool = all {
    claimed' = claimed.set(m, false),
    uploads' = uploads.filter(u => u.from != m),
    replies' = replies.filter(r => r.machine != m),
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent,
    listed' = listed, revoked' = revoked,
    keptBy' = keptBy, keptVersion' = keptVersion, keptState' = keptState,
  }

  // `Event::Lacking`: as its link opens, the machine learns that the hub
  // keeps no package of a space it lists under it.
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

  // An upload arrives whole: the hub keeps it while the directory lists the
  // space under its machine and holds nothing newer of it, and refuses it
  // otherwise.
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

  // The space moves to `to`, which imports the copy of the machine it
  // leaves; the directory lists it there (`Change::Listed`).
  action moves(dest: str): bool = all {
    listed != NONE,
    listed != dest,
    // An import refuses a space its machine still has (`ensure_not_here`).
    not(copies.get(dest)),
    not(revoked.contains(dest)),
    copies' = copies.set(listed, false).set(dest, true),
    gained' = gained.set(dest, gained.get(dest) + 1),
    version' = version.set(dest, version.get(listed)),
    // The source's record of its sends goes with its space.
    send' = send.set(listed, Current).set(dest, Changed),
    sent' = sent.set(listed, UNSENT).set(dest, UNSENT),
    listed' = dest,
    keptBy' = if (keepsListed(keptBy, dest)) keptBy else NONE,
    claimed' = claimed, uploads' = uploads, replies' = replies, revoked' = revoked,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // `dest` takes the space over from the package the hub keeps, while its
  // machine stays away with its copy; the directory lists it under `dest`.
  // A takeover needs that machine offline (`record_takeover`), whose link
  // dropped its uploads, and a hand-over's final package waited for the
  // upload under way, so no upload of it runs.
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

  // A machine the space was taken from retires its copy as its link opens
  // (`Change::Retired`).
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

  // The space ends on the machine it is listed under, as by its removal
  // (`Change::Listed` with no machine).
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

  // The hub revokes a machine, whose spaces leave its directory
  // (`Change::Revoked`).
  action revokes(m: str): bool = all {
    not(revoked.contains(m)),
    revoked' = revoked.union(Set(m)),
    listed' = if (listed == m) NONE else listed,
    keptBy' = if (keptBy == m) NONE else keptBy,
    copies' = copies, gained' = gained, version' = version, send' = send, sent' = sent, claimed' = claimed,
    uploads' = uploads, replies' = replies,
    keptVersion' = keptVersion, keptState' = keptState,
  }

  // A machine reports that it is not at risk, and is out of risk or not
  // (`Change::NotAtRisk`).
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

  // ---- Invariants

  // The hub keeps a package only of the machine its directory lists the
  // space under, so no package outlives its space's move, takeover or end.
  val noPackageOutlivesItsListing = keptBy != NONE implies keptBy == listed

  // A send is recorded before its stream starts: every upload under way
  // from the copy its machine still has finds that copy's sends at
  // sending.
  val anUploadIsRecordedFirst = uploads.forall(u =>
    (copies.get(u.from) and gained.get(u.from) == u.copy) implies send.get(u.from) == Sending)

  // A machine runs one upload of the space at a time, which its claim
  // carries out.
  val oneUploadAtATime = MACHINES.forall(m =>
    uploads.filter(u => u.from == m).size() <= 1
      and (uploads.exists(u => u.from == m) implies claimed.get(m)))

  // What a machine counts as sent is a version its copy had.
  val sentIsNeverAhead = MACHINES.forall(m => sent.get(m) <= version.get(m))

  val invariants = and {
    noPackageOutlivesItsListing,
    anUploadIsRecordedFirst,
    oneUploadAtATime,
    sentIsNeverAhead,
  }

  // ---- Scenarios

  // #3352: the package the laptop sent goes once its space moves to the
  // desk, which sends none of its own yet.
  run aPackageGoesWhenItsSpaceMovesTest =
    init
      .then(change("laptop"))
      .then(look("laptop"))
      .then(begin("laptop", false))
      .then(arrives({ from: "laptop", copy: 0, version: 1, handedOver: false }))
      .expect(keptBy == "laptop")
      .then(moves("desk"))
      .expect(keptBy == NONE and invariants)

  // #3352: the package a takeover went by goes with its listing, and the
  // machine that took the space over sends its own.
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

  // A send a restart cut off reads as changed and goes again; the hub
  // refuses the laptop's package once the space left it.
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

  // A send whose link drops leaves its machine retrying, and a package
  // that arrives once its space moved is refused. A package a hand-over
  // sent stays though its machine is out of risk.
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

  // An upload under way keeps its machine's space from a takeover until
  // the link drops it, so a retired copy's late package never reaches the
  // copy that came back from the takeover.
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

  // A send that began on a copy the takeover retired speaks no more for
  // the copy that came back: its reply leaves the new copy's sends alone.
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
