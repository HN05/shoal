// The handoff of an ACP agent's permission requests and elicitations from
// the execution wrapper to the daemon, as docs/design/agents.md describes
// it. The wrapper asks the daemon about each request and waits for its
// reply. A tool call's permission decides it at once, or opens an approval
// request that the wrapper reads until it is decided, then asks again to use
// the approval. An elicitation opens a question thread that the wrapper
// reads until it is answered or resolved. The turn's end or a cancel
// interrupts a request at any step: the wrapper withdraws what it waits
// for, and waits for an ask still in flight to withdraw what that opens.
// A reply the daemon sends arrives; a daemon restart that loses one is left
// out, and leaves what it opened to the user.
module agent_requests {
  // The agent's requests, each a tool call or an elicitation.
  pure val CALLS = Set(1, 2)

  type Kind = ToolCall | Elicitation

  // The space's `agent_tool_calls` permission; `gate` decides as
  // `propose` does, with the gate as the decider.
  type Mode = Direct | Propose | Deny

  // An approval request or a question thread: open, decided, answered,
  // resolved without an answer, withdrawn by the wrapper, or an approval
  // used by the ask it let.
  type ItemState = Open | Approved | Denied | Answered | Unanswered | Withdrawn | Used

  type Item = { call: int, state: ItemState }

  // What the agent receives.
  type Outcome = Allowed | Rejected | Replied | Declined | Cancelled

  // Where the wrapper stands with a request: not yet asked, asking, asking
  // with the turn interrupted, waiting for an item, or answered.
  type Stage = Unasked | Asking | Draining | Waiting(int) | Done(Outcome)

  // The daemon's reply to an ask: a verdict, or the item it opened or found.
  type Reply = Verdict(bool) | Opened(int)

  var mode: Mode
  var kinds: int -> Kind
  var stages: int -> Stage
  // The items the daemon keeps, by number.
  var items: int -> Item
  var nextItem: int
  // The asks the daemon has yet to serve.
  var sent: Set[int]
  // The replies on their way to the wrapper.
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

  // The item a request waits for; 0, which numbers no item, for none.
  pure def waitedFor(stage: Stage): int = match stage {
    | Waiting(id) => id
    | _ => 0
  }

  def itemsOf(c: int, state: ItemState): Set[int] =
    items.keys().filter(id => items.get(id).call == c and items.get(id).state == state)

  // `items` with item `id` in `state`.
  def moved(id: int, state: ItemState): int -> Item =
    items.put(id, { ...items.get(id), state: state })

  // `items` with item `id` withdrawn, where it is still open.
  def withdrawn(id: int): int -> Item =
    if (items.get(id).state == Open) moved(id, Withdrawn) else items

  // The wrapper asks about request `c`.
  action ask(c: int): bool = all {
    stages.get(c) == Unasked,
    stages' = stages.put(c, Asking),
    sent' = sent.union(Set(c)),
    mode' = mode, kinds' = kinds, items' = items, nextItem' = nextItem, replies' = replies,
  }

  // The daemon serves the ask of request `c`: an elicitation opens a
  // question; a tool call takes its verdict, uses an approval of it, or
  // opens an approval request where none is open. Stands for
  // `Coordination::ask_tool_call` and the opening of a question thread.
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

  // The wrapper receives the daemon's reply about request `c`. Interrupted,
  // it withdraws the item the reply names and cancels the request.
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

  // What the agent receives once the item it waited for ends as `state`.
  pure def outcomeOf(state: ItemState): Outcome =
    if (state == Answered) Replied
    else if (state == Unanswered) Declined
    else Rejected

  // The wrapper reads the item request `c` waits for, once it is decided:
  // an approval it asks again to use, a refusal it rejects, an answer it
  // replies with and a question resolved without one it declines.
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

  // The user, or the gate, decides the open item `id`: approves or denies
  // an approval request, or answers a question or resolves it unanswered.
  action decide(id: int, yes: bool): bool = all {
    items.keys().contains(id),
    items.get(id).state == Open,
    val toolCall = kinds.get(items.get(id).call) == ToolCall
    items' = moved(id, if (toolCall) { if (yes) Approved else Denied }
      else { if (yes) Answered else Unanswered }),
    mode' = mode, kinds' = kinds, stages' = stages, nextItem' = nextItem,
    sent' = sent, replies' = replies,
  }

  // The turn that made request `c` ends, or is cancelled: a request that
  // waits for an item withdraws it, and one still asking drains its reply.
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

  // No item stays open once its request is answered: the wrapper withdraws
  // what it no longer waits for.
  val noOrphanedItem: bool = items.keys().forall(id =>
    items.get(id).state == Open implies not(stages.get(items.get(id).call).isDone())
  )

  // A tool call is allowed only by its permission or an approval it used.
  val allowedAsPermitted: bool = CALLS.forall(c =>
    stages.get(c) == Done(Allowed) implies (mode == Direct or itemsOf(c, Used) != Set())
  )

  // An approval lets one ask.
  val usedOnce: bool = CALLS.forall(c => itemsOf(c, Used).size() <= 1)

  // A request has at most one item open.
  val oneOpenItem: bool = CALLS.forall(c => itemsOf(c, Open).size() <= 1)

  val invariants: bool = noOrphanedItem and allowedAsPermitted and usedOnce and oneOpenItem

  // A cancel while the daemon opens an approval request withdraws it once
  // the reply arrives.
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

  // A proposed call waits for its approval, then asks again and uses it.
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

  // A request reads nothing while its item is open.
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

  // Under `direct` and `deny`, a call is decided at once and opens nothing.
  run aDeniedPermissionRejectsAtOnceTest =
    initWith(Deny, ToolCall, ToolCall)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(all { assert(stages.get(1) == Done(Rejected) and items == Map()), ask(2) })

  // A question resolved without an answer declines the elicitation.
  run anUnansweredQuestionDeclinesTest =
    initWith(Direct, Elicitation, Elicitation)
      .then(ask(1))
      .then(serve(1))
      .then(receive(1))
      .then(decide(1, false))
      .then(read(1))
      .then(all { assert(stages.get(1) == Done(Declined)), ask(2) })

  // An interrupt while the wrapper waits withdraws the open item.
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
