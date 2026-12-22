// One member's catch-up with the hub, as docs/design/hub.md (Replicas of
// other machines) says. The hub numbers every machine's changes in its
// store's log and forwards them over a link that closes and opens. It lists
// its members on a stream of its own, so the latest listing reaches the
// member in any order with the deliveries. The member's session asks for
// each listed machine's changes after its cursor, or for a snapshot, and
// applies what arrives.
//
// Each machine has one record. A value of 0 is no record, and a hub row
// that keeps 0 is the record's removal marker.
module catch_up {
  pure val MACHINES = Set("m1", "m2")
  // The order the session's maps keep the machines in.
  pure val ORDER = ["m1", "m2"]
  pure val VALUES = Set(0, 1, 2)
  pure val MAX_SEQUENCE = 8
  pure val MAX_LOG = 2
  pure val MAX_TIME = 3
  pure val MAX_LOSSES = 3

  type Reach = Online | Away(int)
  type Freshness = Unknown | Current | Stale(int)

  // A log of 0 is no cursor; the hub's logs count from 1.
  type Cursor = { log: int, sequence: int }
  pure val NO_CURSOR: Cursor = { log: 0, sequence: 0 }

  type Row = { kept: bool, value: int, sequence: int }
  pure val NO_ROW: Row = { kept: false, value: 0, sequence: 0 }

  type CatchUp = { machine: str, snapshot: bool, cursor: Cursor }

  // A snapshot carries the record. A batch carries the row's value where
  // `changed`, and 0 otherwise.
  type Delivery = {
    machine: str,
    snapshot: bool,
    after: int,
    cursor: Cursor,
    changed: bool,
    value: int,
  }

  type Source = {
    listed: bool,
    reach: Reach,
    cursor: Cursor,
    caughtUp: bool,
    awaiting: bool,
    freshness: Freshness,
  }
  pure val UNLISTED: Source = {
    listed: false,
    reach: Online,
    cursor: NO_CURSOR,
    caughtUp: false,
    awaiting: false,
    freshness: Unknown,
  }

  type Judgement = Applies | Outdated | Resyncs(CatchUp)

  // The hub.
  var log: int
  var sequence: int
  var rows: str -> Row
  var expired: str -> int
  var members: Set[str]
  // A machine that leaves never rejoins, since joining again gives it a
  // new ID. One machine leaves at most, so the other keeps changing.
  var departed: Set[str]
  var reach: str -> Reach
  // How far the hub sent each machine's changes on the open link; -1
  // before it answered the member's catch-up of the machine.
  var sent: str -> int
  var now: int
  // The link, and how often it closed.
  var open: bool
  var losses: int
  var requests: List[CatchUp]
  var deliveries: List[Delivery]
  // Whether a listing waits to reach the member.
  var listing: bool
  // The member's session and replica.
  var sources: str -> Source
  var replica: str -> int

  pure def resumes(request: CatchUp, log: int, expiredThrough: int): bool =
    not(request.snapshot) and request.cursor.log == log
      and request.cursor.sequence >= expiredThrough

  pure def judge(held: Cursor, d: Delivery): Judgement =
    if (held.log != d.cursor.log)
      if (d.snapshot) Applies
      else Resyncs({ machine: d.machine, snapshot: true, cursor: NO_CURSOR })
    else if (d.cursor.sequence < held.sequence) Outdated
    else if (not(d.snapshot) and d.after > held.sequence)
      Resyncs({ machine: d.machine, snapshot: false, cursor: held })
    else Applies

  pure def catchUpOf(m: str, s: Source): CatchUp =
    if (s.cursor.log == 0) { machine: m, snapshot: true, cursor: NO_CURSOR }
    else { machine: m, snapshot: false, cursor: s.cursor }

  pure def settle(s: Source): Source =
    if (not(s.caughtUp)) s
    else match s.reach {
      | Online => { ...s, freshness: Current }
      | Away(since) => { ...s, freshness: Stale(since) }
    }

  pure def lose(s: Source, at: int): Source = {
    ...s,
    caughtUp: false,
    awaiting: false,
    freshness: if (s.freshness == Current) Stale(at) else s.freshness,
  }

  pure def appended(requests: List[CatchUp], asked: List[CatchUp]): List[CatchUp] =
    requests.concat(asked)

  action unchangedHub = all {
    log' = log,
    sequence' = sequence,
    rows' = rows,
    expired' = expired,
    members' = members,
    departed' = departed,
    reach' = reach,
    now' = now,
    losses' = losses,
  }

  action unchangedMember = all { sources' = sources, replica' = replica }

  action init = all {
    log' = 1,
    sequence' = 0,
    rows' = MACHINES.mapBy(_ => NO_ROW),
    expired' = MACHINES.mapBy(_ => 0),
    members' = Set(),
    departed' = Set(),
    reach' = MACHINES.mapBy(_ => Online),
    sent' = MACHINES.mapBy(_ => -1),
    now' = 0,
    open' = false,
    losses' = 0,
    requests' = [],
    deliveries' = [],
    listing' = false,
    sources' = MACHINES.mapBy(_ => UNLISTED),
    replica' = MACHINES.mapBy(_ => 0),
  }

  // A member changes its record, and the hub forwards the change on a link
  // where it answered the member's catch-up of it.
  action change(m: str, v: int): bool = all {
    m.in(members),
    reach.get(m) == Online,
    sequence < MAX_SEQUENCE,
    v != rows.get(m).value,
    val s = sequence + 1
    val forwards = open and sent.get(m) >= 0
    val batch = {
      machine: m,
      snapshot: false,
      after: sent.get(m),
      cursor: { log: log, sequence: s },
      changed: true,
      value: v,
    }
    all {
      sequence' = s,
      rows' = rows.set(m, { kept: true, value: v, sequence: s }),
      deliveries' = if (forwards) deliveries.append(batch) else deliveries,
      sent' = if (forwards) sent.set(m, s) else sent,
    },
    log' = log, expired' = expired, members' = members, departed' = departed,
    reach' = reach, now' = now, losses' = losses,
    open' = open, requests' = requests, listing' = listing,
    unchangedMember,
  }

  // The hub forgets a removal marker, and how far it forgot them.
  action expire(m: str): bool = all {
    rows.get(m).kept,
    rows.get(m).value == 0,
    rows' = rows.set(m, NO_ROW),
    expired' = expired.set(m, rows.get(m).sequence),
    log' = log, sequence' = sequence, members' = members, departed' = departed,
    reach' = reach, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, deliveries' = deliveries,
    listing' = listing,
    unchangedMember,
  }

  action join(m: str): bool = all {
    not(m.in(members)),
    not(m.in(departed)),
    members' = members.union(Set(m)),
    reach' = reach.set(m, Online),
    listing' = (listing or open),
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    departed' = departed, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, deliveries' = deliveries,
    unchangedMember,
  }

  // The hub drops a machine that leaves, with its rows.
  action leave(m: str): bool = all {
    m.in(members),
    departed == Set(),
    members' = members.exclude(Set(m)),
    departed' = departed.union(Set(m)),
    rows' = rows.set(m, NO_ROW),
    sent' = sent.set(m, -1),
    listing' = (listing or open),
    log' = log, sequence' = sequence, expired' = expired, reach' = reach, now' = now, losses' = losses,
    open' = open, requests' = requests, deliveries' = deliveries,
    unchangedMember,
  }

  action goAway(m: str): bool = all {
    m.in(members),
    reach.get(m) == Online,
    reach' = reach.set(m, Away(now)),
    listing' = (listing or open),
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, deliveries' = deliveries,
    unchangedMember,
  }

  action comeBack(m: str): bool = all {
    m.in(members),
    reach.get(m) != Online,
    reach' = reach.set(m, Online),
    listing' = (listing or open),
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, deliveries' = deliveries,
    unchangedMember,
  }

  action tick = all {
    now < MAX_TIME,
    now' = now + 1,
    losses' = losses,
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, reach' = reach,
    sent' = sent, open' = open, requests' = requests, deliveries' = deliveries,
    listing' = listing,
    unchangedMember,
  }

  // The link closes, with what it carried.
  action loseLink = all {
    open,
    losses < MAX_LOSSES,
    open' = false,
    losses' = losses + 1,
    requests' = [],
    deliveries' = [],
    listing' = false,
    sent' = MACHINES.mapBy(_ => -1),
    sources' = MACHINES.mapBy(m =>
      if (sources.get(m).listed) lose(sources.get(m), now) else sources.get(m)),
    replica' = replica,
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, reach' = reach, now' = now,
  }

  // The link opens: the session asks for every listed machine, and the hub
  // sends its listing.
  action openLink = all {
    not(open),
    open' = true,
    val asking = ORDER.select(m => sources.get(m).listed and not(sources.get(m).awaiting))
    requests' = asking.foldl([], (asked, m) => asked.append(catchUpOf(m, sources.get(m)))),
    sources' = MACHINES.mapBy(m =>
      if (sources.get(m).listed) { ...sources.get(m), awaiting: true } else sources.get(m)),
    replica' = replica,
    deliveries' = deliveries,
    listing' = true,
    sent' = sent,
    unchangedHub,
  }

  // The hub starts on a new store, under a new log, with the records its
  // machines report again.
  action restartHub = all {
    not(open),
    log < MAX_LOG,
    log' = log + 1,
    sequence' = 1,
    rows' = MACHINES.mapBy(m =>
      if (rows.get(m).kept and rows.get(m).value != 0)
        { kept: true, value: rows.get(m).value, sequence: 1 }
      else NO_ROW),
    expired' = MACHINES.mapBy(_ => 0),
    members' = members, departed' = departed, reach' = reach, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, deliveries' = deliveries,
    listing' = listing,
    unchangedMember,
  }

  // The hub answers the member's oldest catch-up of one of its members.
  action answer = all {
    open,
    requests.length() > 0,
    val request = requests.head()
    val m = request.machine
    val row = rows.get(m)
    val through = { log: log, sequence: sequence }
    val changed = row.kept and row.sequence > request.cursor.sequence
    val delivery =
      if (resumes(request, log, expired.get(m))) {
        machine: m,
        snapshot: false,
        after: request.cursor.sequence,
        cursor: through,
        changed: changed,
        value: if (changed) row.value else 0,
      } else {
        machine: m,
        snapshot: true,
        after: 0,
        cursor: through,
        changed: true,
        value: row.value,
      }
    all {
      requests' = requests.tail(),
      deliveries' = if (m.in(members)) deliveries.append(delivery) else deliveries,
      sent' = if (m.in(members)) sent.set(m, sequence) else sent,
    },
    open' = open, listing' = listing,
    unchangedHub,
    unchangedMember,
  }

  // The member's session takes the oldest delivery.
  action receive = all {
    open,
    deliveries.length() > 0,
    val d = deliveries.head()
    val s = sources.get(d.machine)
    val judged = if (s.listed) judge(s.cursor, d) else Outdated
    val held = if (d.snapshot or d.changed) d.value else replica.get(d.machine)
    val applied = settle({ ...s, cursor: d.cursor, caughtUp: true, awaiting: false })
    all {
      deliveries' = deliveries.tail(),
      match judged {
        | Applies => all {
          replica' = replica.set(d.machine, held),
          sources' = sources.set(d.machine, applied),
          requests' = requests,
        }
        | Outdated => all { replica' = replica, sources' = sources, requests' = requests }
        | Resyncs(asked) => all {
          replica' = replica,
          sources' = sources.set(d.machine, { ...s, awaiting: true }),
          requests' = if (s.awaiting) requests else requests.append(asked),
        }
      },
    },
    open' = open, listing' = listing, sent' = sent,
    unchangedHub,
  }

  // The member's session takes the hub's listing: it drops each machine
  // the hub no longer lists and asks for a snapshot of each it newly lists.
  action receiveListing = all {
    open,
    listing,
    listing' = false,
    sources' = MACHINES.mapBy(m =>
      if (not(m.in(members))) UNLISTED
      else if (sources.get(m).listed) settle({ ...sources.get(m), reach: reach.get(m) })
      else { ...UNLISTED, listed: true, reach: reach.get(m), awaiting: true }),
    replica' = MACHINES.mapBy(m => if (m.in(members)) replica.get(m) else 0),
    val asking = ORDER.select(m => m.in(members) and not(sources.get(m).listed))
    requests' = requests.concat(asking.foldl([], (asked, m) =>
      asked.append({ machine: m, snapshot: true, cursor: NO_CURSOR }))),
    open' = open, deliveries' = deliveries, sent' = sent,
    unchangedHub,
  }

  action step = {
    nondet m = MACHINES.oneOf()
    nondet v = VALUES.oneOf()
    any {
      change(m, v),
      expire(m),
      join(m),
      leave(m),
      goAway(m),
      comeBack(m),
      tick,
      loseLink,
      openLink,
      restartHub,
      answer,
      receive,
      receiveListing,
    }
  }

  // Nothing waits on the link.
  val quiet = open and requests == [] and deliveries == [] and not(listing)

  // The replica holds records only of the machines the session lists.
  val heldListed = MACHINES.forall(m => replica.get(m) != 0 implies sources.get(m).listed)

  // Once the link is quiet, the replica holds every member's record as the
  // hub keeps it, and nothing of other machines.
  val quietAgrees = quiet implies MACHINES.forall(m => all {
    sources.get(m).listed == m.in(members),
    replica.get(m) == (if (m.in(members)) rows.get(m).value else 0),
  })

  val currentReached = MACHINES.forall(m => sources.get(m).freshness == Current implies all {
    open,
    sources.get(m).caughtUp,
    sources.get(m).reach == Online,
  })

  // Once the link is quiet, a member is current while the hub reaches it,
  // and otherwise last current when the hub last reached it.
  val quietFreshness = quiet implies members.forall(m =>
    sources.get(m).freshness == (match reach.get(m) {
      | Online => Current
      | Away(since) => Stale(since)
    }))

  val invariants = all { heldListed, quietAgrees, currentReached, quietFreshness }

  // A cursor below the hub's expiry point takes a snapshot, so the member
  // drops a record whose removal marker the hub forgot.
  run forgottenRemovalTakesSnapshotTest =
    init
      .then(openLink)
      .then(join("m1"))
      .then(receiveListing)
      .then(answer)
      .then(receive)
      .then(change("m1", 1))
      .then(receive)
      .then(loseLink)
      .then(change("m1", 0))
      .then(expire("m1"))
      .then(openLink)
      .then(answer)
      .then(all { assert(deliveries.head().snapshot), receive })
      .then(receiveListing)
      .then(all { assert(quiet and replica.get("m1") == 0), tick })
}
