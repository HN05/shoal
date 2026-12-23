// One machine's push of its state records to the hub's replica, as
// docs/design/hub.md (The hub's replica) says. The machine's view numbers
// its batches in a log each run of the daemon takes anew. The machine keeps
// the latest batches that change a state record, unless it lost some it
// had yet to receive, so a link that reopens resumes from the cursor the
// hub holds. Otherwise the machine sends a snapshot, and the hub numbers
// only a record that differs from its row. It keeps batches only once a
// push sent a snapshot, so a machine that never pushes keeps none. Its
// first delivery on each link comes at once: a snapshot, or one batch
// through the last kept one with the record's latest change, which is
// empty if it has nothing to send. The hub lists the machine online from
// the first delivery it takes until the link closes, so its row then holds
// the record as of that delivery's sending, unless the machine had missed
// batches it had yet to notice.
//
// The model has one push stream at a time. The hub lists a machine online
// until the last of its streams ends, so a stream left over from before a
// restart keeps it online until that stream ends, and onlineFollowsView
// holds only once a machine has a single stream.
//
// The machine has one record. A value of 0 is no record, and a hub row
// that keeps 0 is the record's removal marker.
module replica_push {
  pure val VALUES = Set(0, 1, 2)
  // The batches the machine keeps to resume from.
  pure val KEPT = 2
  pure val MAX_SEQUENCE = 5
  pure val MAX_RESTARTS = 2
  pure val MAX_LOSSES = 3
  pure val MAX_LAGS = 2

  // A log of 0 is no cursor; the view's logs count from 1.
  type Cursor = { log: int, sequence: int }
  pure val NO_CURSOR: Cursor = { log: 0, sequence: 0 }

  type Batch = { sequence: int, value: int }

  // A snapshot carries the record. A batch carries the record's value as
  // of its cursor where `changed`. The first delivery on a link is
  // `first`.
  type Delivery = {
    snapshot: bool, after: int, cursor: Cursor, changed: bool, value: int, first: bool,
  }

  // The record as of the link's first delivery, and whether the machine
  // then held every batch it published.
  type AsOf = { whole: bool, value: int }
  pure val NO_AS_OF: AsOf = { whole: false, value: 0 }

  // Whether the hub took the link's first delivery, and its row then.
  type Caught = { taken: bool, row: int }
  pure val NOT_CAUGHT: Caught = { taken: false, row: 0 }

  type Judgement = Applies | Outdated | Refused

  // The machine: its record and its view.
  var value: int
  var log: int
  var sequence: int
  var restarts: int
  // The batches that changed the record, after `from`, which is -1 while
  // a lost batch leaves the kept ones short of any snapshot.
  var kept: List[Batch]
  var from: int
  // Whether a push sent a snapshot, before which the machine keeps no
  // batches.
  var wanted: bool
  // Whether the machine missed batches and has yet to notice.
  var missing: bool
  var lags: int
  // The link, and how often it closed.
  var open: bool
  var losses: int
  // The cursor the hub sent when the link opened, until the machine reads
  // it.
  var held: List[Cursor]
  var started: bool
  // How far the machine sent its records on the open link, and whether it
  // owes the hub its first delivery there.
  var sent: Cursor
  var owed: bool
  var asOf: AsOf
  var pushes: List[Delivery]
  // The hub's row of the record, its cursor of the machine, and its log's
  // last number.
  var row: int
  var rowSequence: int
  var pushed: Cursor
  var hubSequence: int
  // Whether the hub took a delivery on the open link, which lists the
  // machine online.
  var online: bool
  var caught: Caught
  // How often the record and the row changed.
  var changes: int
  var rowChanges: int

  pure def judge(held: Cursor, d: Delivery): Judgement =
    if (held.log != d.cursor.log)
      if (d.snapshot) Applies else Refused
    else if (d.cursor.sequence < held.sequence) Outdated
    else if (not(d.snapshot) and d.after > held.sequence) Refused
    else Applies

  // Whether the kept batches continue a copy held through `c`.
  pure def covers(c: Cursor, log: int, from: int): bool =
    c.log == log and from >= 0 and from <= c.sequence

  pure def evicted(kept: List[Batch], from: int): { kept: List[Batch], from: int } =
    if (kept.length() > KEPT)
      { kept: kept.tail(), from: if (from < 0) from else kept.head().sequence }
    else { kept: kept, from: from }

  action unchangedLink = all {
    open' = open,
    losses' = losses,
    held' = held,
    started' = started,
    sent' = sent,
    owed' = owed,
    asOf' = asOf,
    pushes' = pushes,
    online' = online,
    caught' = caught,
  }

  action unchangedHub = all {
    row' = row,
    rowSequence' = rowSequence,
    pushed' = pushed,
    hubSequence' = hubSequence,
    rowChanges' = rowChanges,
  }

  action init = all {
    value' = 0,
    log' = 1,
    sequence' = 0,
    restarts' = 0,
    kept' = [],
    from' = -1,
    wanted' = false,
    missing' = false,
    lags' = 0,
    open' = false,
    losses' = 0,
    held' = [],
    started' = false,
    sent' = NO_CURSOR,
    owed' = false,
    asOf' = NO_AS_OF,
    pushes' = [],
    online' = false,
    caught' = NOT_CAUGHT,
    row' = 0,
    rowSequence' = 0,
    pushed' = NO_CURSOR,
    hubSequence' = 0,
    changes' = 0,
    rowChanges' = 0,
  }

  // The view publishes a batch. One that changes no state record leaves
  // the kept batches as they were.
  action publish(v: int, state: bool): bool = all {
    sequence < MAX_SEQUENCE,
    state implies v != value,
    not(state) implies v == value,
    val s = sequence + 1
    val kept_now =
      if (state and wanted and not(missing)) evicted(kept.append({ sequence: s, value: v }), from)
      else { kept: kept, from: from }
    all {
      sequence' = s,
      value' = v,
      changes' = if (state) changes + 1 else changes,
      kept' = kept_now.kept,
      from' = kept_now.from,
    },
    wanted' = wanted,
    log' = log, restarts' = restarts, missing' = missing, lags' = lags,
    unchangedLink,
    unchangedHub,
  }

  // The machine falls behind the view's batches and misses some.
  action fallBehind = all {
    not(missing),
    lags < MAX_LAGS,
    missing' = true,
    lags' = lags + 1,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, changes' = changes,
    unchangedLink,
    unchangedHub,
  }

  // The machine notices what it missed and forgets the kept batches.
  action notice = all {
    missing,
    missing' = false,
    kept' = [],
    from' = -1,
    wanted' = wanted,
    lags' = lags,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    changes' = changes,
    unchangedLink,
    unchangedHub,
  }

  // The machine's daemon restarts: its view takes a new log, and the link
  // closes with what it carried.
  action restart = all {
    restarts < MAX_RESTARTS,
    restarts' = restarts + 1,
    log' = log + 1,
    sequence' = 0,
    kept' = [],
    from' = -1,
    wanted' = false,
    missing' = false,
    open' = false,
    held' = [],
    started' = false,
    sent' = NO_CURSOR,
    owed' = false,
    asOf' = NO_AS_OF,
    pushes' = [],
    online' = false,
    caught' = NOT_CAUGHT,
    value' = value, lags' = lags, losses' = losses, changes' = changes,
    unchangedHub,
  }

  action loseLink = all {
    open,
    losses < MAX_LOSSES,
    open' = false,
    losses' = losses + 1,
    held' = [],
    started' = false,
    sent' = NO_CURSOR,
    owed' = false,
    asOf' = NO_AS_OF,
    pushes' = [],
    online' = false,
    caught' = NOT_CAUGHT,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, missing' = missing, lags' = lags, changes' = changes,
    unchangedHub,
  }

  // The link opens, and the hub writes the cursor it holds.
  action openLink = all {
    not(open),
    open' = true,
    held' = [pushed],
    started' = false,
    sent' = NO_CURSOR,
    owed' = false,
    asOf' = NO_AS_OF,
    pushes' = [],
    online' = false,
    caught' = NOT_CAUGHT,
    losses' = losses,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, missing' = missing, lags' = lags, changes' = changes,
    unchangedHub,
  }

  // The machine reads the hub's cursor, from which it sends.
  action start = all {
    open,
    held.length() > 0,
    held' = [],
    started' = true,
    sent' = held.head(),
    owed' = true,
    open' = open, losses' = losses, pushes' = pushes, online' = online,
    asOf' = asOf, caught' = caught,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, missing' = missing, lags' = lags, changes' = changes,
    unchangedHub,
  }

  // The kept batches cannot continue what the machine sent, so it sends a
  // snapshot of its view. After a lost batch it noticed, the kept batches
  // continue the snapshot. One it has yet to notice it notices before it
  // keeps another batch.
  action sendSnapshot = all {
    open,
    started,
    not(covers(sent, log, from)),
    val at = { log: log, sequence: sequence }
    all {
      pushes' = pushes.append({
        snapshot: true, after: 0, cursor: at, changed: true, value: value, first: owed,
      }),
      sent' = at,
      owed' = false,
      asOf' = if (owed) { whole: true, value: value } else asOf,
      from' = if (from < 0) sequence else from,
      kept' = if (from < 0) kept.select(b => b.sequence > sequence) else kept,
      wanted' = true,
    },
    open' = open, losses' = losses, held' = held, started' = started, online' = online,
    caught' = caught,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    missing' = missing, lags' = lags, changes' = changes,
    unchangedHub,
  }

  // The machine's first delivery on the link brings the kept batches
  // after what the hub holds as one batch, with the record's value as of
  // the last of them. With none, it is an empty batch at the hub's cursor.
  action sendFirst = all {
    open,
    started,
    owed,
    covers(sent, log, from),
    val after = kept.select(b => b.sequence > sent.sequence)
    val changed = after.length() > 0
    val cursor = if (changed) { log: log, sequence: after[after.length() - 1].sequence } else sent
    all {
      pushes' = pushes.append({
        snapshot: false,
        after: sent.sequence,
        cursor: cursor,
        changed: changed,
        value: if (changed) after[after.length() - 1].value else 0,
        first: true,
      }),
      sent' = cursor,
    },
    owed' = false,
    asOf' = { whole: not(missing), value: value },
    open' = open, losses' = losses, held' = held, started' = started, online' = online,
    caught' = caught,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, missing' = missing, lags' = lags, changes' = changes,
    unchangedHub,
  }

  // The machine sends the next kept batch after what it sent.
  action sendBatch = all {
    open,
    started,
    not(owed),
    covers(sent, log, from),
    val after = kept.select(b => b.sequence > sent.sequence)
    all {
      after.length() > 0,
      val b = after.head()
      val cursor = { log: log, sequence: b.sequence }
      all {
        pushes' = pushes.append({
          snapshot: false,
          after: sent.sequence,
          cursor: cursor,
          changed: true,
          value: b.value,
          first: false,
        }),
        sent' = cursor,
      },
    },
    owed' = owed,
    asOf' = asOf,
    open' = open, losses' = losses, held' = held, started' = started, online' = online,
    caught' = caught,
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, missing' = missing, lags' = lags, changes' = changes,
    unchangedHub,
  }

  // The hub takes the oldest delivery, numbering the row only when its
  // value differs, or ends the stream at one it refuses. Taking one lists
  // the machine online. Taking the first records the row it leaves.
  action receive = all {
    open,
    pushes.length() > 0,
    val d = pushes.head()
    match judge(pushed, d) {
      | Applies => all {
        val renumbers = d.changed and d.value != row
        val taken = if (d.changed) d.value else row
        all {
          pushes' = pushes.tail(),
          pushed' = d.cursor,
          row' = taken,
          caught' = if (d.first) { taken: true, row: taken } else caught,
          hubSequence' = if (renumbers) hubSequence + 1 else hubSequence,
          rowSequence' = if (renumbers) hubSequence + 1 else rowSequence,
          rowChanges' = if (renumbers) rowChanges + 1 else rowChanges,
        },
        open' = open, losses' = losses, held' = held, started' = started, sent' = sent,
        owed' = owed, asOf' = asOf, online' = true,
      }
      | Outdated => all {
        pushes' = pushes.tail(),
        caught' = if (d.first) { taken: true, row: row } else caught,
        open' = open, losses' = losses, held' = held, started' = started, sent' = sent,
        owed' = owed, asOf' = asOf, online' = true,
        unchangedHub,
      }
      | Refused => all {
        open' = false,
        losses' = losses,
        held' = [],
        started' = false,
        sent' = NO_CURSOR,
        owed' = false,
        asOf' = NO_AS_OF,
        pushes' = [],
        online' = false,
        caught' = NOT_CAUGHT,
        unchangedHub,
      }
    },
    value' = value, log' = log, sequence' = sequence, restarts' = restarts,
    kept' = kept, from' = from, wanted' = wanted, missing' = missing, lags' = lags, changes' = changes,
  }

  action step = {
    nondet v = VALUES.oneOf()
    nondet state = Set(true, false).oneOf()
    any {
      publish(v, state),
      fallBehind,
      notice,
      restart,
      loseLink,
      openLink,
      start,
      sendSnapshot,
      sendFirst,
      sendBatch,
      receive,
    }
  }

  // The machine has sent every change it holds, and the hub took it.
  val quiet = all {
    open,
    started,
    not(owed),
    pushes == [],
    not(missing),
    covers(sent, log, from),
    kept.select(b => b.sequence > sent.sequence) == [],
  }

  // Once the push is quiet, the hub's row holds the machine's record.
  val quietAgrees = quiet implies row == value

  // The row changes no more often than the record, so a snapshot after a
  // restart renumbers nothing that stayed.
  val renumbersOnlyChanges = rowChanges <= changes

  // The kept batches all follow `from`, in order.
  val keptFollow = kept.indices().forall(i => all {
    kept[i].sequence > from,
    i > 0 implies kept[i].sequence > kept[i - 1].sequence,
  })

  // A machine keeps no batches until a push sent a snapshot.
  val keptOnlyOnceWanted = not(wanted) implies kept == []

  // Once the push is quiet, the hub lists the machine online.
  val quietOnline = quiet implies online

  // The hub lists the machine online only while its row continues the
  // machine's current view.
  val onlineFollowsView = online implies pushed.log == log

  // Once the hub takes the link's first delivery, which lists the machine
  // online, its row holds the record as of that delivery's sending, unless
  // the machine had missed batches it had yet to notice.
  val firstBringsTheRecord = (caught.taken and asOf.whole) implies caught.row == asOf.value

  val invariants = all {
    quietAgrees,
    renumbersOnlyChanges,
    keptFollow,
    keptOnlyOnceWanted,
    quietOnline,
    onlineFollowsView,
    firstBringsTheRecord,
  }

  // A link that reopens under the same log resumes from the hub's cursor,
  // without a snapshot.
  run reopenedLinkResumesTest =
    init
      .then(openLink)
      .then(start)
      .then(sendSnapshot)
      .then(receive)
      .then(loseLink)
      .then(publish(1, true))
      .then(openLink)
      .then(start)
      .then(all { assert(covers(sent, log, from)), sendFirst })
      .then(all { assert(not(pushes.head().snapshot)), receive })
      .then(all { assert(quiet and row == 1), loseLink })

  // A machine that reopens the link with several kept batches brings them
  // in its first delivery, so the hub lists it online with the record as
  // the last of them left it.
  run aFirstDeliveryBringsEveryKeptBatchTest =
    init
      .then(openLink)
      .then(start)
      .then(sendSnapshot)
      .then(receive)
      .then(loseLink)
      .then(publish(1, true))
      .then(publish(2, true))
      .then(openLink)
      .then(start)
      .then(sendFirst)
      .then(all { assert(pushes.length() == 1), receive })
      .then(all { assert(online and row == 2 and caught == { taken: true, row: 2 }), loseLink })

  // A link that reopens with nothing new sends an empty batch first, which
  // lists the machine online.
  run reopenedLinkConfirmsTest =
    init
      .then(openLink)
      .then(start)
      .then(sendSnapshot)
      .then(receive)
      .then(loseLink)
      .then(openLink)
      .then(start)
      .then(all { assert(not(online)), sendFirst })
      .then(receive)
      .then(all { assert(quiet and online and rowChanges == 0), loseLink })

  // A restart takes a new log, so the machine sends a snapshot, which
  // leaves an unchanged row's number as it was.
  run restartSnapshotKeepsNumberTest =
    init
      .then(publish(1, true))
      .then(openLink)
      .then(start)
      .then(sendSnapshot)
      .then(receive)
      .then(restart)
      .then(openLink)
      .then(start)
      .then(all { assert(not(covers(sent, log, from))), sendSnapshot })
      .then(receive)
      .then(all { assert(quiet and rowChanges == 1), loseLink })
}
