// A copy of an alert to a set on another machine, and its withdrawal.
// `send` and `withdraw` model `crates/shoal-coordination/src/alerts/sets.rs`
// and `withdrawal.rs` on the machine that numbers the alert, `keep` and
// `takeBack` model `record_copy` and `withdraw_kept_copy` on the machine that
// keeps the copy, `returnCopy` and `takeReturn` model `returning.rs` on either,
// `leave` and `release` model a machine leaving the network and `departures.rs`,
// and the link and the hub's queue model `send_or_hold` in
// `crates/shoal-hub/src/routing.rs`.
module set_alerts {
  type Call = SendCopy | WithdrawCopy
  type Sender = Unsent | Sending | Sent | Withdrawing | Withdrawn
  type Copy = NoCopy | Unread | Read

  type State = {
    sender: Sender,
    online: bool,
    // The calls on their way over an open link, which arrive in any order.
    passing: Set[Call],
    // The calls the hub holds, which it delivers in order, again after a
    // lost answer.
    held: List[Call],
    copy: Copy,
    // Whether the copy's delivery was recorded, so one that comes again
    // makes no other.
    delivered: bool,
    // Models `withdrawn_copies`.
    dropped: bool,
    // Whether the owner counts the machine among those that may have the
    // alert unread, which keeps the alert and its number.
    owed: bool,
    // Whether the machine has yet to return the copy it recorded.
    awaited: bool,
    // Whether a return is on its way, over a link or held by the hub.
    returning: bool,
    // Whether the machine left the network for good.
    left: bool,
  }

  var st: State

  action init = {
    st' = {
      sender: Unsent,
      online: true,
      passing: Set(),
      held: [],
      copy: NoCopy,
      delivered: false,
      dropped: false,
      owed: false,
      awaited: false,
      returning: false,
      left: false,
    }
  }

  pure def called(s: State, call: Call, waiting: Sender, done: Sender): State =
    if (s.online) { ...s, passing: s.passing.union(Set(call)), sender: waiting }
    else { ...s, held: s.held.append(call), sender: done }

  action send = all {
    st.sender == Unsent,
    not(st.left),
    st' = { ...called(st, SendCopy, Sending, Sent), owed: true },
  }

  // The claim on the alert's copies keeps a withdrawal from starting while
  // they are sent.
  action withdraw = all {
    st.sender == Sent,
    st.owed,
    not(st.left),
    st' = {
      val asked = called(st, WithdrawCopy, Withdrawing, Withdrawn)
      { ...asked, owed: asked.sender != Withdrawn }
    },
  }

  pure def keep(s: State): State =
    if (s.dropped or s.delivered) s else { ...s, copy: Unread, delivered: true, awaited: true }

  pure def takeBack(s: State): State =
    { ...s, dropped: true, copy: if (s.copy == Unread) NoCopy else s.copy }

  pure def handled(s: State, call: Call): State = match call {
    | SendCopy => keep(s)
    | WithdrawCopy => takeBack(s)
  }

  pure def answered(s: State, call: Call): State = match call {
    | SendCopy => if (s.sender == Sending) { ...s, sender: Sent } else s
    | WithdrawCopy =>
      if (s.sender == Withdrawing) { ...s, sender: Withdrawn, owed: false } else s
  }

  action arrive(call: Call): bool = all {
    st.passing.contains(call),
    st' = answered(handled({ ...st, passing: st.passing.exclude(Set(call)) }, call), call),
  }

  // The sender gives up on an answer, with the call still on its way.
  action giveUp = all {
    Set(Sending, Withdrawing).contains(st.sender),
    st' = { ...st, sender: Sent },
  }

  action deliverHeld(acknowledged: bool): bool = all {
    st.online,
    st.held.length() > 0,
    st' = {
      val kept = handled(st, st.held.head())
      if (acknowledged) { ...kept, held: st.held.tail() } else kept
    },
  }

  action disconnect = all {
    st.online,
    st' = {
      ...st,
      online: false,
      passing: Set(),
      sender: if (Set(Sending, Withdrawing).contains(st.sender)) Sent else st.sender,
    },
  }

  action reconnect = all {
    not(st.online),
    not(st.left),
    st' = { ...st, online: true },
  }

  // The hub drops what it held for a machine that leaves.
  action leave = all {
    not(st.online),
    not(st.left),
    st' = { ...st, left: true, held: [] },
  }

  // The claim on the alert's copies keeps the owner from releasing a machine
  // while it sends or withdraws them.
  action release = all {
    st.left,
    st.owed,
    not(Set(Sending, Withdrawing).contains(st.sender)),
    st' = { ...st, owed: false },
  }

  action read = all {
    st.copy == Unread,
    st' = { ...st, copy: Read },
  }

  // The hub takes a return for an owner that is offline.
  action returnCopy(taken: bool): bool = all {
    st.awaited,
    st.copy != Unread,
    st' = { ...st, returning: true, awaited: not(taken) },
  }

  // The claim on the alert's copies keeps a return waiting while they are
  // sent or withdrawn.
  action takeReturn(acknowledged: bool): bool = all {
    st.returning,
    not(Set(Sending, Withdrawing).contains(st.sender)),
    st' = {
      ...st,
      returning: false,
      owed: false,
      awaited: st.awaited and not(acknowledged),
    },
  }

  action loseReturn = all {
    st.returning,
    st.awaited,
    st' = { ...st, returning: false },
  }

  action step = {
    nondet call = Set(SendCopy, WithdrawCopy).oneOf()
    nondet acknowledged = Set(true, false).oneOf()
    any {
      send,
      withdraw,
      arrive(call),
      giveUp,
      deliverHeld(acknowledged),
      disconnect,
      reconnect,
      leave,
      release,
      read,
      returnCopy(acknowledged),
      takeReturn(acknowledged),
      loseReturn,
    }
  }

  // Once a withdrawal is answered, or the hub delivered all it held, nobody
  // in the network may still read the alert as new, whatever arrives later.
  val withdrawnReachesNobody =
    (st.sender == Withdrawn and st.held.length() == 0 and not(st.left)) implies st.copy != Unread

  val withdrawalStands = st.dropped implies st.copy != Unread

  // The sender can withdraw the alert, and its number names no other, while
  // somebody may read it as new.
  val ownerKeepsWhatIsUnread =
    (st.copy == Unread and not(st.left)) implies (st.owed or st.sender == Withdrawn)

  // An owner that still counts on a machine whose copy arrived hears from it.
  val readCopyIsReturned =
    (st.owed and st.delivered and st.copy != Unread) implies (st.awaited or st.returning)

  val invariants = and {
    withdrawnReachesNobody,
    withdrawalStands,
    ownerKeepsWhatIsUnread,
    readCopyIsReturned,
  }

  // The hub still holds the copy when a withdrawal goes over the new link.
  run withdrawalOvertakesHeldCopyTest =
    init
      .then(disconnect)
      .then(send)
      .then(reconnect)
      .then(withdraw)
      .then(arrive(WithdrawCopy))
      .expect(st.sender == Withdrawn)
      .then(deliverHeld(true))
      .expect(st.copy == NoCopy)

  run copyDeliveredAgainStaysReadTest =
    init
      .then(disconnect)
      .then(send)
      .then(reconnect)
      .then(deliverHeld(false))
      .then(read)
      .then(deliverHeld(true))
      .expect(st.copy == Read)
      .then(withdraw)
      .then(arrive(WithdrawCopy))
      .expect(st.copy == Read)

  run readCopyFreesTheNumberOnceItsReturnArrivesTest =
    init
      .then(send)
      .then(arrive(SendCopy))
      .then(read)
      .then(returnCopy(false))
      .then(loseReturn)
      .expect(st.owed)
      .then(returnCopy(true))
      .then(takeReturn(true))
      .expect(not(st.owed) and not(st.awaited))

  run departedMachineFreesTheNumberTest =
    init
      .then(send)
      .then(arrive(SendCopy))
      .then(disconnect)
      .then(leave)
      .expect(st.owed and st.copy == Unread)
      .then(release)
      .expect(not(st.owed))

  run offlineMachineDropsTheCopyOnceItConnectsTest =
    init
      .then(send)
      .then(arrive(SendCopy))
      .then(disconnect)
      .then(withdraw)
      .expect(st.copy == Unread)
      .then(reconnect)
      .then(deliverHeld(true))
      .expect(st.copy == NoCopy)
}
