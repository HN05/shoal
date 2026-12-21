module notices {
  var provisional: List[int]
  var issued: int
  var outbox: List[int]
  var accepted: int
  var queue: List[int]
  var applied: int
  var restored: int
  var closed: bool
  var online: bool
  var active: bool
  var deferred: bool
  var through: int
  var returned: int

  def allowed(n: int): bool =
    through == 0 or n <= through or (returned > 0 and n > returned)

  val latest = if (restored > applied) restored else applied
  def prior(n: int): int = if (n % 4 == 1 or n % 4 == 2) applied else latest

  action init = all {
    provisional' = [],
    through' = 0, returned' = 0,
    deferred' = false,
    issued' = 0, outbox' = [], accepted' = 0, queue' = [],
    applied' = 0, restored' = 0, closed' = false, online' = true, active' = true,
  }

  val offlineChange = through > 0 and returned == 0 and (not(online) or provisional.length() > 0)

  action commit = all {
    provisional' = if (offlineChange) provisional.append(issued + 1) else provisional,
    through' = through, returned' = returned,
    latest <= issued or through > 0,
    deferred' = deferred,
    issued' = issued + 1, outbox' = if (offlineChange) outbox else outbox.append(issued + 1),
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = active,
  }

  action submit = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    active, outbox.length() > 0,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = outbox.head(),
    queue' = if (outbox.head() > accepted and allowed(outbox.head())) queue.append(outbox.head()) else queue,
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = active,
  }

  action acknowledge = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    outbox.length() > 0, outbox.head() == accepted,
    deferred' = deferred,
    issued' = issued, outbox' = outbox.tail(),
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = active,
  }

  action deliver = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    online, queue.length() > 0,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    val n = queue.head()
    val take = not(deferred) and n > prior(n)
    all {
      applied' = if (take and n % 4 != 0) n else applied,
      restored' = if (take and n % 4 == 0) n else restored,
      closed' = if (take) n % 2 == 1 else closed,
    },
    online' = online, active' = active,
  }

  action retire = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    queue.length() > 0, queue.head() <= prior(queue.head()),
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue.tail(),
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = active,
  }

  action refuse = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    queue.length() > 0, queue.head() > prior(queue.head()),
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue.tail(),
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = active,
  }

  action lateClose = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    applied > 1,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = active,
  }

  action restart = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = restored, closed' = closed, online' = not(online), active' = active,
  }

  action switchRole = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = restored, closed' = closed, online' = online, active' = not(active),
  }

  action newOwner = all {
    through == 0, issued > 0, latest <= issued,
    provisional' = provisional,
    through' = issued, returned' = 0,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = issued + 1, restored' = restored, closed' = (issued + 1) % 2 == 1,
    online' = online, active' = active,
  }

  action returnSpace = all {
    through > 0, returned == 0, issued > through,
    provisional' = [],
    through' = through, returned' = issued,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = restored, closed' = closed,
    online' = online, active' = active,
  }

  action importSpace = all {
    through == 0,
    provisional' = provisional,
    through' = through, returned' = returned,
    (issued == 1 or issued == 2), latest <= issued,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = issued + 1, closed' = closed,
    online' = online, active' = active,
  }

  action importHere = all {
    through == 0,
    provisional' = provisional,
    through' = through, returned' = returned,
    (issued == 1 or issued == 2 or issued == 5), latest <= issued,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = issued, restored' = issued + 1, closed' = issued % 2 == 1,
    online' = online, active' = active,
  }

  action removeAfterMove = all {
    through == 0,
    provisional' = provisional,
    through' = through, returned' = returned,
    issued == 2, latest <= issued,
    deferred' = deferred,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = 3, restored' = restored, closed' = true,
    online' = online, active' = active,
  }

  action restoreOffline = all {
    through == 0,
    provisional' = provisional,
    through' = through, returned' = returned,
    issued == 2, latest <= issued,
    deferred' = true,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = 3, restored' = restored, closed' = true,
    online' = online, active' = active,
  }

  action restoreAfterMove = all {
    through == 0,
    provisional' = provisional,
    through' = through, returned' = returned,
    deferred, online,
    deferred' = false,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied, restored' = applied + 1, closed' = false,
    online' = online, active' = active,
  }

  action restoreBeforeRemoval = all {
    through == 0,
    provisional' = provisional,
    through' = through, returned' = returned,
    issued == 2, latest <= issued,
    deferred' = false,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = issued, restored' = issued + 2, closed' = false,
    online' = online, active' = active,
  }

  action reserveBeforeUndo = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    deferred, online,
    val restore = applied + 1
    val completion = restore + 1
    val undo = completion + 1
    all {
      deferred' = false,
      issued' = issued, outbox' = outbox,
      accepted' = accepted, queue' = queue,
      applied' = undo, restored' = restore, closed' = false,
      online' = online, active' = active,
    },
  }

  action releasePredecessor = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    deferred, online,
    val provisionalCompletion = applied
    val provisionalApplied = 0
    provisionalCompletion > provisionalApplied,
    val reservations = [applied + 1, applied + 2, 0]
    val count = reservations.foldl(0, (n, _) => if (reservations[n] > 0) n + 1 else n)
    val released = reservations.slice(0, count)
    val waiting = if (count < reservations.length()) Set("writer") else Set()
    val ready = ["writer", "other"].select(opener => not(waiting.contains(opener)))
    all {
      ready == ["other"],
      released.length() == 2,
      deferred' = false,
      issued' = issued, outbox' = outbox,
      accepted' = accepted, queue' = queue,
      applied' = released[1], restored' = applied + 3, closed' = true,
      online' = online, active' = active,
    },
  }

  action joinAfterUndo = all {
    provisional' = provisional,
    through' = through, returned' = returned,
    deferred, online,
    val inherited = [1, 2]
    val departing = [3, 4]
    val afterLeave = inherited.concat(departing)
    val reported = afterLeave.append(5)
    reported == [1, 2, 3, 4, 5],
    deferred' = false,
    issued' = issued, outbox' = outbox,
    accepted' = accepted, queue' = queue,
    applied' = applied + 5, restored' = applied + 3, closed' = false,
    online' = online, active' = active,
  }

  action step = any { restoreOffline, restoreAfterMove, importHere, removeAfterMove, importSpace, newOwner, returnSpace, switchRole, commit, submit, acknowledge, deliver, retire, refuse, lateClose, restart, restoreBeforeRemoval, any { reserveBeforeUndo, releasePredecessor, joinAfterUndo } }

  val invariants = all {
    deferred implies (closed and applied == 3 and restored < applied),
    issued >= accepted,
    queue.indices().forall(i => allowed(queue[i])),
    through > 0 and returned == 0 implies applied == through + 1,
    (accepted >= latest or latest == issued + 1 or (through > 0 and latest == through + 1) or (issued == 2 and restored == 6 and (applied == 5 or applied == 8)) or (issued == 2 and (applied == 2 or applied == 3 or applied == 6) and restored == 4)),
    closed == (if (restored > issued and applied != 3) applied % 2 == 1 else latest % 2 == 1),
    returned > 0 implies provisional.length() == 0,
    outbox.length() == 0 implies (issued == accepted or issued == returned or provisional.length() > 0),
    queue.indices().forall(i => (queue[i] >= prior(queue[i]) or latest > issued or queue[i] <= through) and queue[i] <= accepted),
    queue.indices().forall(i => i == 0 or queue[i - 1] < queue[i]),
  }

  run returnAfterOfflineCloseTest =
    init.then(commit).then(newOwner).then(restart).then(commit).then(commit)
      .expect(provisional == [2, 3]).then(returnSpace).then(restart)
      .expect(provisional == [] and outbox == [1] and not(closed))

  run importBeforeCompletionTest =
    init.then(commit).then(importSpace).then(submit).then(deliver)
      .expect(closed and applied == 1 and restored == 2)

  run localImportBeforeUndoTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(importHere).expect(not(closed) and applied == 2)
      .then(submit).then(deliver).expect(not(closed) and applied == 2)

  run localImportAfterRemovalTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .expect(closed and applied == 3)
      .then(commit).then(commit).then(importHere)
      .expect(closed and applied == 5 and restored == 6)
      .then(submit).then(acknowledge).then(deliver).then(retire)
      .then(submit).then(deliver).expect(closed and applied == 5)

  run importBeforeUndoTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(importSpace).then(submit).then(deliver)
      .expect(not(closed) and applied == 2 and restored == 3)

  run removalOvertakesUndoTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(removeAfterMove).then(submit).then(deliver).then(retire)
      .expect(closed and applied == 3)

  run reportOvertakesRemovalTest =
    init.then(commit).then(commit).then(restoreBeforeRemoval).then(lateClose)
      .expect(not(closed) and restored == 4 and applied == 2)

  run standaloneBeforeJoinTest =
    init.then(commit).then(commit).then(restoreOffline).then(joinAfterUndo)
      .then(lateClose).expect(not(closed) and applied == 8 and restored == 6)

  run ownershipBeforeConfirmationTest =
    init.then(commit).then(commit).then(restoreOffline).then(releasePredecessor)
      .expect(closed and applied == 5 and restored == 6)

  run enableHubBeforeReportTest =
    init.then(commit).then(commit).then(restoreOffline).then(switchRole)
      .then(reserveBeforeUndo).then(lateClose)
      .expect(not(closed) and applied == 6 and restored == 4)

  run exportBeforeConfirmationTest =
    init.then(commit).then(commit).then(restoreOffline).then(reserveBeforeUndo)
      .then(lateClose).expect(not(closed) and applied == 6 and restored == 4)

  run formerOwnerRestoresTest =
    init.then(commit).then(commit).then(restart).then(restoreOffline)
      .expect(deferred and closed).then(restart).then(restoreAfterMove).then(lateClose)
      .expect(not(closed) and restored > applied)

  run returnAfterTakeoverTest =
    init.then(commit).then(newOwner).then(commit).then(commit)
      .then(submit).then(acknowledge).then(submit).then(acknowledge)
      .then(returnSpace).then(submit).then(acknowledge).then(commit).then(submit)
      .expect(not(closed) and applied == 2 and queue == [1, 4])

  run delayedUndoTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(newOwner).then(submit).then(deliver).then(retire)
      .expect(closed and applied == 3)

  run removeAndRestoreTest =
    init.then(commit).then(submit).then(acknowledge).then(deliver).then(retire)
      .then(commit).then(commit).then(commit).then(submit).then(acknowledge)
      .then(submit).then(acknowledge).then(submit).then(deliver).then(retire)
      .then(deliver).then(deliver).then(retire).then(deliver).then(lateClose)
      .expect(not(closed) and restored == 4)

  run lostReplyTest =
    init.then(commit).then(restart).then(commit).then(submit).then(submit)
      .then(acknowledge).then(submit).then(restart).then(deliver).then(deliver)
      .then(retire).then(deliver).then(lateClose).expect(not(closed) and applied == 2)
}
