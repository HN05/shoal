module notices {
  var issued: int
  var outbox: List[int]
  var accepted: int
  var queue: List[int]
  var applied: int
  var closed: bool
  var online: bool

  action init = all {
    issued' = 0, outbox' = [], accepted' = 0, queue' = [],
    applied' = 0, closed' = false, online' = true,
  }

  action commit = all {
    issued' = issued + 1, outbox' = outbox.append(issued + 1),
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online,
  }

  action submit = all {
    outbox.length() > 0,
    issued' = issued, outbox' = outbox,
    accepted' = outbox.head(),
    queue' = if (outbox.head() > accepted) queue.append(outbox.head()) else queue,
    applied' = applied, closed' = closed, online' = online,
  }

  action acknowledge = all {
    outbox.length() > 0, outbox.head() == accepted,
    issued' = issued, outbox' = outbox.tail(),
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online,
  }

  action deliver = all {
    online, queue.length() > 0,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = queue.head(), closed' = queue.head() % 2 == 1, online' = online,
  }

  action retire = all {
    queue.length() > 0, queue.head() == applied,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue.tail(),
    applied' = applied, closed' = closed, online' = online,
  }

  action refuse = all {
    queue.length() > 0, queue.head() > applied,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue.tail(),
    applied' = applied, closed' = closed, online' = online,
  }

  action lateClose = all {
    applied > 1,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online,
  }

  action restart = all {
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = not(online),
  }

  action step = any { commit, submit, acknowledge, deliver, retire, refuse, lateClose, restart }

  val invariants = all {
    issued >= accepted, accepted >= applied, closed == (applied % 2 == 1),
    outbox.length() == 0 implies issued == accepted,
    queue.indices().forall(i => queue[i] >= applied and queue[i] <= accepted),
    queue.indices().forall(i => i == 0 or queue[i - 1] < queue[i]),
  }

  run lostReplyTest =
    init.then(commit).then(restart).then(commit).then(submit).then(submit)
      .then(acknowledge).then(submit).then(restart).then(deliver).then(deliver)
      .then(retire).then(deliver).then(lateClose).expect(not(closed) and applied == 2)
}
