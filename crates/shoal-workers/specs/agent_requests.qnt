// The actions model `execution/acp/answers.rs` in `crates/shoal-workers/src`,
// and `Coordination::ask_tool_call` in `crates/shoal-coordination`.
module agent_requests {
  pure val CALLS = Set(1, 2)

  type Kind = ToolCall | Elicitation

  type Mode = Direct | Propose | Deny

  type ItemState = Open | Approved | Denied | Answered | Unanswered | Withdrawn | Used

  type Item = { call: int, state: ItemState }

  type Outcome = Allowed | Rejected | Replied | Declined | Cancelled

  type Stage = Unasked | Asking | Draining | Waiting(int) | Done(Outcome)

  type Reply = Verdict(bool) | Opened(int)

  var mode: Mode
  var kinds: int -> Kind
  var stages: int -> Stage
  var items: int -> Item
  var nextItem: int
  var sent: Set[int]
  var replies: int -> Reply

  action initWith(m: Mode, first: Kind, second: Kind): bool = all {
    mode' = m,
    kinds' = Map(1 -> first, 2 -> second),
    stages' = CALLS.mapBy(_ => Unasked),
    items' = Map(),
    nextItem' = 1,
    sent' = Set(),
    replies' = Map(),
  }

  action init = {
    nondet m = Set(Direct, Propose, Deny).oneOf()
    nondet first = Set(ToolCall, Elicitation).oneOf()
    nondet second = Set(ToolCall, Elicitation).oneOf()
    initWith(m, first, second)
  }

  pure def isDone(stage: Stage): bool = match stage {
    | Done(_) => true
    | _ => false
  }

  pure def waitedFor(stage: Stage): int = match stage {
    | Waiting(id) => id
    | _ => 0
  }

  def itemsOf(c: int, state: ItemState): Set[int] =
    items.keys().filter(id => items.get(id).call == c and items.get(id).state == state)

  def moved(id: int, state: ItemState): int -> Item =
    items.put(id, { ...items.get(id), state: state })

  def withdrawn(id: int): int -> Item =
    if (items.get(id).state == Open) moved(id, Withdrawn) else items

  // Models `permission`, `elicitation`.
  action ask(c: int): bool = all {
    stages.get(c) == Unasked,
    stages' = stages.put(c, Asking),
    sent' = sent.union(Set(c)),
    mode' = mode, kinds' = kinds, items' = items, nextItem' = nextItem, replies' = replies,
  }

  // Models `Coordination::ask_tool_call` and the opening of a question thread.
  action serve(c: int): bool = all {
    sent.contains(c),
    sent' = sent.exclude(Set(c)),
    mode' = mode, kinds' = kinds, stages' = stages,
    val approved = itemsOf(c, Approved)
    val open = itemsOf(c, Open)
    if (kinds.get(c) == ToolCall and mode != Propose) all {
      replies' = replies.put(c, Verdict(mode == Direct)),
      items' = items, nextItem' = nextItem,
    } else if (kinds.get(c) == ToolCall and approved != Set()) all {
      nondet id = approved.oneOf()
      items' = moved(id, Used),
      replies' = replies.put(c, Verdict(true)),
      nextItem' = nextItem,
    } else if (kinds.get(c) == ToolCall and open != Set()) all {
      nondet id = open.oneOf()
      replies' = replies.put(c, Opened(id)),
      items' = items, nextItem' = nextItem,
    } else all {
      items' = items.put(nextItem, { call: c, state: Open }),
      replies' = replies.put(c, Opened(nextItem)),
      nextItem' = nextItem + 1,
    },
  }

  // Models `permission`, `elicitation`.
  action receive(c: int): bool = all {
    replies.keys().contains(c),
    replies' = replies.keys().exclude(Set(c)).mapBy(k => replies.get(k)),
    mode' = mode, kinds' = kinds, nextItem' = nextItem, sent' = sent,
    val reply = replies.get(c)
    match stages.get(c) {
      | Draining => all {
          items' = match reply {
            | Opened(id) => withdrawn(id)
            | Verdict(_) => items
          },
          stages' = stages.put(c, Done(Cancelled)),
        }
      | _ => all {
          items' = items,
          stages' = stages.put(c, match reply {
            | Verdict(allowed) => Done(if (allowed) Allowed else Rejected)
            | Opened(id) => Waiting(id)
          }),
        }
    },
  }

  pure def outcomeOf(state: ItemState): Outcome =
    if (state == Answered) Replied
    else if (state == Unanswered) Declined
    else Rejected

  // Models `Settling::next`, `answered`.
  action read(c: int): bool = all {
    waitedFor(stages.get(c)) != 0,
    readItem(c, waitedFor(stages.get(c))),
  }

  action readItem(c: int, id: int): bool = all {
    items.get(id).state != Open,
    if (items.get(id).state == Approved) all {
      stages' = stages.put(c, Asking),
      sent' = sent.union(Set(c)),
    } else all {
      stages' = stages.put(c, Done(outcomeOf(items.get(id).state))),
      sent' = sent,
    },
    mode' = mode, kinds' = kinds, items' = items, nextItem' = nextItem, replies' = replies,
  }

  action decide(id: int, yes: bool): bool = all {
    items.keys().contains(id),
    items.get(id).state == Open,
    val toolCall = kinds.get(items.get(id).call) == ToolCall
    items' = moved(id, if (toolCall) { if (yes) Approved else Denied }
      else { if (yes) Answered else Unanswered }),
    mode' = mode, kinds' = kinds, stages' = stages, nextItem' = nextItem,
    sent' = sent, replies' = replies,
  }

  // Models `Interrupts::next`.
  action interrupt(c: int): bool = all {
    any {
      all {
        stages.get(c) == Asking,
        stages' = stages.put(c, Draining),
        items' = items,
      },
      all {
        waitedFor(stages.get(c)) != 0,
        stages' = stages.put(c, Done(Cancelled)),
        items' = withdrawn(waitedFor(stages.get(c))),
      },
    },
    mode' = mode, kinds' = kinds, nextItem' = nextItem, sent' = sent, replies' = replies,
  }

  action step = any {
    nondet c = CALLS.oneOf()
    any { ask(c), serve(c), receive(c), read(c), interrupt(c) },
    nondet id = items.keys().union(Set(0)).oneOf()
    nondet yes = Set(true, false).oneOf()
    decide(id, yes),
  }

  val noOrphanedItem: bool = items.keys().forall(id =>
    items.get(id).state == Open implies not(stages.get(items.get(id).call).isDone())
  )

  val allowedAsPermitted: bool = CALLS.forall(c =>
    stages.get(c) == Done(Allowed) implies (mode == Direct or itemsOf(c, Used) != Set())
  )

  val usedOnce: bool = CALLS.forall(c => itemsOf(c, Used).size() <= 1)

  val oneOpenItem: bool = CALLS.forall(c => itemsOf(c, Open).size() <= 1)

  val invariants: bool = noOrphanedItem and allowedAsPermitted and usedOnce and oneOpenItem

  run aCancelWhileAskingWithdrawsTheApprovalRequestTest =
    initWith(Propose, ToolCall, ToolCall)
      .then(ask(1))
      .then(interrupt(1))
      .then(serve(1))
      .then(receive(1))
      .then(all {
        assert(stages.get(1) == Done(Cancelled) and items.get(1).state == Withdrawn),
        decide(1, true).fail(),
      })

  run aCancelWhileAskingWithdrawsTheQuestionTest =
    initWith(Direct, Elicitation, ToolCall)
      .then(ask(1))
      .then(interrupt(1))
      .then(serve(1))
      .then(receive(1))
      .then(all {
        assert(stages.get(1) == Done(Cancelled) and items.get(1).state == Withdrawn),
        ask(2),
      })

  run anApprovedCallIsAllowedOnceTest =
    initWith(Propose, ToolCall, ToolCall)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(all { assert(stages.get(1) == Waiting(1)), decide(1, true) })
      .then(read(1))
      .then(serve(1))
      .then(receive(1))
      .then(all {
        assert(stages.get(1) == Done(Allowed) and items.get(1).state == Used),
        ask(2),
      })

  run anOpenItemIsNotReadTest =
    initWith(Propose, ToolCall, ToolCall)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(read(1))
      .fail()

  run aDeniedCallIsRejectedTest =
    initWith(Propose, ToolCall, ToolCall)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(decide(1, false))
      .then(read(1))
      .then(all { assert(stages.get(1) == Done(Rejected)), ask(2) })

  run aDeniedPermissionRejectsAtOnceTest =
    initWith(Deny, ToolCall, ToolCall)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(all { assert(stages.get(1) == Done(Rejected) and items == Map()), ask(2) })

  run anUnansweredQuestionDeclinesTest =
    initWith(Direct, Elicitation, Elicitation)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(decide(1, false))
      .then(read(1))
      .then(all { assert(stages.get(1) == Done(Declined)), ask(2) })

  run anInterruptWhileWaitingWithdrawsTheItemTest =
    initWith(Propose, ToolCall, Elicitation)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(interrupt(1))
      .then(all {
        assert(stages.get(1) == Done(Cancelled) and items.get(1).state == Withdrawn),
        ask(2),
      })
}
