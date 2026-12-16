module notices {
  var issued: int
  var outbox: List[int]
  var accepted: int
  var queue: List[int]
  var applied: int
  var closed: bool
  var online: bool
  var active: bool

  action init = all {
    issued' = 0, outbox' = [], accepted' = 0, queue' = [],
    applied' = 0, closed' = false, online' = true, active' = true,
  }

  action commit = all {
    applied <= issued,
    issued' = issued + 1, outbox' = outbox.append(issued + 1),
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online, active' = active,
  }

  action submit = all {
    active, outbox.length() > 0,
    issued' = issued, outbox' = outbox,
    accepted' = outbox.head(),
    queue' = if (outbox.head() > accepted) queue.append(outbox.head()) else queue,
    applied' = applied, closed' = closed, online' = online, active' = active,
  }

  action acknowledge = all {
    outbox.length() > 0, outbox.head() == accepted,
    issued' = issued, outbox' = outbox.tail(),
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online, active' = active,
  }

  action deliver = all {
    online, queue.length() > 0,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = if (queue.head() > applied) queue.head() else applied,
    closed' = if (queue.head() > applied) queue.head() % 2 == 1 else closed,
    online' = online, active' = active,
  }

  action retire = all {
    queue.length() > 0, queue.head() <= applied,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue.tail(),
    applied' = applied, closed' = closed, online' = online, active' = active,
  }

  action refuse = all {
    queue.length() > 0, queue.head() > applied,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue.tail(),
    applied' = applied, closed' = closed, online' = online, active' = active,
  }

  action lateClose = all {
    applied > 1,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online, active' = active,
  }

  action restart = all {
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = not(online), active' = active,
  }

  action switchRole = all {
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, closed' = closed, online' = online, active' = not(active),
  }

  action newOwner = all {
    issued > 0, applied <= issued,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = issued + 1, closed' = (issued + 1) % 2 == 1,
    online' = online, active' = active,
  }

  action step = any { newOwner, switchRole, commit, submit, acknowledge, deliver, retire, refuse, lateClose, restart }

  val invariants = all {
    issued >= accepted, (accepted >= applied or applied == issued + 1), closed == (applied % 2 == 1),
    outbox.length() == 0 implies issued == accepted,
    queue.indices().forall(i => (queue[i] >= applied or applied > issued) and queue[i] <= accepted),
    queue.indices().forall(i => i == 0 or queue[i - 1] < queue[i]),
  }

  run delayedUndoTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(newOwner).then(submit).then(deliver).then(retire)
      .expect(closed and applied == 3)

  run removeAndRestoreTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(commit).then(commit).then(submit).then(acknowledge)
      .then(submit).then(acknowledge).then(submit).then(deliver).then(retire)
      .then(deliver).then(deliver).then(retire).then(deliver).then(lateClose)
      .expect(not(closed) and applied == 4)

  run lostReplyTest =
    init.then(commit).then(restart).then(commit).then(submit).then(submit)
      .then(acknowledge).then(submit).then(restart).then(deliver).then(deliver)
      .then(retire).then(deliver).then(lateClose).expect(not(closed) and applied == 2)
}
