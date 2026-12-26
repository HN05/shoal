// One member's catch-up with the hub, as docs/design/hub.md (Replicas of
// other machines) says. The hub numbers every machine's changes in its
// store's log and forwards them, a short wait after they change, over a
// link that closes and opens. It lists its members on the same stream, in
// order with the deliveries, and forwards the changed rows before a new
// listing, so no listing runs ahead of the rows. The member's session asks
// for each listed machine's changes after its cursor, or for a snapshot,
// and applies what arrives. The member stores each step's records with
// their cursors before the step shows, so its daemon restarts from them.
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
  pure val MAX_RESTARTS = 2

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

  // What the member's store keeps of a machine: its record with the cursor
  // it holds the machine through, and when the record was last current as
  // far as the member recorded.
  type Stored = { held: bool, cursor: Cursor, value: int, lastCurrent: int }
  pure val NOT_STORED: Stored = { held: false, cursor: NO_CURSOR, value: 0, lastCurrent: 0 }

  // The hub's members and how it reaches each, as a listing names them.
  type Listing = { members: Set[str], reach: str -> Reach }

  // A listing as the hub sent it, with its log and the number of each
  // machine's row then.
  type Sent = { listing: Listing, log: int, through: str -> int }

  type News = Delivered(Delivery) | Listed(Sent)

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
  // Whether the rows changed since the hub last forwarded them on the open
  // link.
  var pending: bool
  var now: int
  // The link, and how often it closed.
  var open: bool
  var losses: int
  var requests: List[CatchUp]
  var news: List[News]
  // The listing the hub last sent on the open link.
  var listed: Listing
  // The member's session and replica.
  var sources: str -> Source
  var replica: str -> int
  // How far the hub held each machine when the member last took a listing
  // that names it online after it was not.
  var returned: str -> Cursor
  // The member's store, and how often its daemon restarted.
  var stored: str -> Stored
  var restarts: int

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

  // The hub's answer to `request` from the row of its machine, through the
  // log's last number.
  pure def answered(request: CatchUp, log: int, sequence: int, row: Row, expiredThrough: int): Delivery =
    val through = { log: log, sequence: sequence }
    val changed = row.kept and row.sequence > request.cursor.sequence
    if (resumes(request, log, expiredThrough)) {
      machine: request.machine,
      snapshot: false,
      after: request.cursor.sequence,
      cursor: through,
      changed: changed,
      value: if (changed) row.value else 0,
    } else {
      machine: request.machine,
      snapshot: true,
      after: 0,
      cursor: through,
      changed: true,
      value: row.value,
    }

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

  // What the member stores of a machine at `at`.
  pure def storedOf(s: Source, value: int, at: int): Stored =
    if (s.cursor.log == 0) NOT_STORED
    else {
      held: true,
      cursor: s.cursor,
      value: value,
      lastCurrent: match s.freshness {
        | Stale(since) => since
        | Current => at
        | Unknown => at
      },
    }

  // The session's source of a machine once the daemon starts from its
  // store. The hub lists it again before it answers, so until then the
  // reach only says that the machine is not known to be there.
  pure def restored(s: Stored): Source =
    if (not(s.held)) UNLISTED
    else {
      listed: true,
      reach: Away(s.lastCurrent),
      cursor: s.cursor,
      caughtUp: false,
      awaiting: false,
      freshness: Stale(s.lastCurrent),
    }

  pure def appended(requests: List[CatchUp], asked: List[CatchUp]): List[CatchUp] =
    requests.concat(asked)

  pure val NO_LISTING: Listing = { members: Set(), reach: MACHINES.mapBy(_ => Online) }

  pure val NO_DELIVERY: Delivery = {
    machine: "", snapshot: false, after: 0, cursor: NO_CURSOR, changed: false, value: 0,
  }

  pure def isDelivery(n: News): bool = match n { | Delivered(_) => true | Listed(_) => false }

  pure def deliveryOf(n: News): Delivery = match n { | Delivered(d) => d | Listed(_) => NO_DELIVERY }

  pure val NO_SENT: Sent = { listing: NO_LISTING, log: 0, through: MACHINES.mapBy(_ => 0) }

  pure def sentOf(n: News): Sent = match n { | Listed(l) => l | Delivered(_) => NO_SENT }

  // The listing the hub sends now.
  def listing: Listing = {
    members: members,
    reach: MACHINES.mapBy(m => if (m.in(members)) reach.get(m) else Online),
  }

  // What the hub forwards now: each machine whose catch-up it answered on
  // the open link and whose row changed since it last sent it, as it
  // answers a catch-up from where it sent it.
  def forwarded: List[str] = ORDER.select(m =>
    m.in(members) and sent.get(m) >= 0 and (forwardOf(m).snapshot or forwardOf(m).changed))

  def forwardOf(m: str): Delivery = answered(
    { machine: m, snapshot: false, cursor: { log: log, sequence: sent.get(m) } },
    log, sequence, rows.get(m), expired.get(m))

  def newsForwarded: List[News] =
    forwarded.foldl(news, (ns, m) => ns.append(Delivered(forwardOf(m))))

  def sentListing: News = Listed({
    listing: listing,
    log: log,
    through: MACHINES.mapBy(m => rows.get(m).sequence),
  })

  def sentForwarded: str -> int =
    MACHINES.mapBy(m =>
      if (forwarded.indices().exists(i => forwarded[i] == m)) sequence else sent.get(m))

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

  action unchangedStore = all { stored' = stored, restarts' = restarts }

  action unchangedMember = all {
    sources' = sources, replica' = replica, returned' = returned, unchangedStore,
  }

  // The member stores what the step leaves of each machine.
  action store(held: str -> Source, records: str -> int): bool = all {
    sources' = held,
    replica' = records,
    stored' = MACHINES.mapBy(m => storedOf(held.get(m), records.get(m), now)),
    restarts' = restarts,
  }

  action init = all {
    log' = 1,
    sequence' = 0,
    rows' = MACHINES.mapBy(_ => NO_ROW),
    expired' = MACHINES.mapBy(_ => 0),
    members' = Set(),
    departed' = Set(),
    reach' = MACHINES.mapBy(_ => Online),
    sent' = MACHINES.mapBy(_ => -1),
    pending' = false,
    now' = 0,
    open' = false,
    losses' = 0,
    requests' = [],
    news' = [],
    listed' = NO_LISTING,
    sources' = MACHINES.mapBy(_ => UNLISTED),
    replica' = MACHINES.mapBy(_ => 0),
    returned' = MACHINES.mapBy(_ => NO_CURSOR),
    stored' = MACHINES.mapBy(_ => NOT_STORED),
    restarts' = 0,
  }

  // A member changes its record, which the hub forwards on the open link
  // a short wait later.
  action change(m: str, v: int): bool = all {
    m.in(members),
    reach.get(m) == Online,
    sequence < MAX_SEQUENCE,
    v != rows.get(m).value,
    val s = sequence + 1
    all {
      sequence' = s,
      rows' = rows.set(m, { kept: true, value: v, sequence: s }),
      pending' = (pending or open),
    },
    log' = log, expired' = expired, members' = members, departed' = departed,
    reach' = reach, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, news' = news,
    listed' = listed,
    unchangedMember,
  }

  // The hub's wait ends: it sends what it forwards.
  action forward = all {
    open,
    pending,
    pending' = false,
    news' = newsForwarded,
    sent' = sentForwarded,
    open' = open, requests' = requests, listed' = listed,
    unchangedHub,
    unchangedMember,
  }

  // The listing changed since the hub last sent one: it forwards the rows
  // that changed, then sends the listing.
  action list = all {
    open,
    listing != listed,
    pending' = false,
    news' = newsForwarded.append(sentListing),
    sent' = sentForwarded,
    listed' = listing,
    open' = open, requests' = requests,
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, reach' = reach, now' = now, losses' = losses,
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
    sent' = sent, open' = open, requests' = requests, news' = news,
    pending' = pending,
    listed' = listed,
    unchangedMember,
  }

  action join(m: str): bool = all {
    not(m.in(members)),
    not(m.in(departed)),
    members' = members.union(Set(m)),
    reach' = reach.set(m, Online),
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    departed' = departed, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, news' = news,
    pending' = pending,
    listed' = listed,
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
    pending' = pending,
    log' = log, sequence' = sequence, expired' = expired, reach' = reach,
    now' = now, losses' = losses,
    open' = open, requests' = requests, news' = news,
    listed' = listed,
    unchangedMember,
  }

  action goAway(m: str): bool = all {
    m.in(members),
    reach.get(m) == Online,
    reach' = reach.set(m, Away(now)),
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed,
    now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, news' = news,
    pending' = pending,
    listed' = listed,
    unchangedMember,
  }

  // The machine pushes again, and the hub lists it online once it took the
  // first delivery, which holds `v`.
  action comeBack(m: str, v: int): bool = all {
    m.in(members),
    reach.get(m) != Online,
    val changed = v != rows.get(m).value
    val s = if (changed) sequence + 1 else sequence
    val row = if (changed) { kept: true, value: v, sequence: s } else rows.get(m)
    all {
      s <= MAX_SEQUENCE,
      sequence' = s,
      rows' = rows.set(m, row),
      pending' = (pending or (changed and open)),
    },
    reach' = reach.set(m, Online),
    log' = log, expired' = expired,
    members' = members, departed' = departed, now' = now, losses' = losses,
    sent' = sent, open' = open, requests' = requests, news' = news,
    listed' = listed,
    unchangedMember,
  }

  action tick = all {
    now < MAX_TIME,
    now' = now + 1,
    losses' = losses,
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, reach' = reach,
    sent' = sent, open' = open, requests' = requests, news' = news,
    pending' = pending,
    listed' = listed,
    unchangedMember,
  }

  // The link closes, with what it carried.
  action loseLink = all {
    open,
    losses < MAX_LOSSES,
    open' = false,
    losses' = losses + 1,
    requests' = [],
    news' = [],
    listed' = NO_LISTING,
    sent' = MACHINES.mapBy(_ => -1),
    pending' = false,
    store(
      MACHINES.mapBy(m =>
        if (sources.get(m).listed) lose(sources.get(m), now) else sources.get(m)),
      replica),
    returned' = returned,
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, reach' = reach,
    now' = now,
  }

  // The member records that the machines it counts as current still are.
  action mark = all {
    MACHINES.exists(m => stored.get(m) != storedOf(sources.get(m), replica.get(m), now)),
    store(sources, replica),
    returned' = returned,
    sent' = sent, open' = open, requests' = requests, news' = news,
    pending' = pending,
    listed' = listed,
    unchangedHub,
  }

  // The member's daemon stops, with or without notice, and starts from its
  // store. The link closes with it.
  action restartMember = all {
    restarts < MAX_RESTARTS,
    restarts' = restarts + 1,
    open' = false,
    requests' = [],
    news' = [],
    listed' = NO_LISTING,
    sent' = MACHINES.mapBy(_ => -1),
    pending' = false,
    sources' = MACHINES.mapBy(m => restored(stored.get(m))),
    replica' = MACHINES.mapBy(m => stored.get(m).value),
    returned' = returned,
    stored' = stored,
    unchangedHub,
  }

  // The link opens: the session asks for every listed machine, and the hub
  // sends its listing first.
  action openLink = all {
    not(open),
    open' = true,
    val asking = ORDER.select(m => sources.get(m).listed and not(sources.get(m).awaiting))
    requests' = asking.foldl([], (asked, m) => asked.append(catchUpOf(m, sources.get(m)))),
    sources' = MACHINES.mapBy(m =>
      if (sources.get(m).listed) { ...sources.get(m), awaiting: true } else sources.get(m)),
    replica' = replica,
    returned' = returned,
    unchangedStore,
    news' = [sentListing],
    listed' = listing,
    sent' = sent,
    pending' = pending,
    log' = log, sequence' = sequence, rows' = rows, expired' = expired,
    members' = members, departed' = departed, reach' = reach, now' = now, losses' = losses,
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
    sent' = sent, open' = open, requests' = requests, news' = news,
    pending' = pending,
    listed' = listed,
    unchangedMember,
  }

  // The hub answers the member's oldest catch-up of one of its members.
  action answer = all {
    open,
    requests.length() > 0,
    val request = requests.head()
    val m = request.machine
    val delivery = answered(request, log, sequence, rows.get(m), expired.get(m))
    all {
      requests' = requests.tail(),
      news' = if (m.in(members)) news.append(Delivered(delivery)) else news,
      sent' = if (m.in(members)) sent.set(m, sequence) else sent,
    },
    open' = open, listed' = listed, pending' = pending,
    unchangedHub,
    unchangedMember,
  }

  // The member's session takes the oldest news, a delivery.
  action receive = all {
    open,
    news.length() > 0,
    isDelivery(news.head()),
    val d = deliveryOf(news.head())
    val s = sources.get(d.machine)
    val judged = if (s.listed) judge(s.cursor, d) else Outdated
    val held = if (d.snapshot or d.changed) d.value else replica.get(d.machine)
    val applied = settle({ ...s, cursor: d.cursor, caughtUp: true, awaiting: false })
    all {
      news' = news.tail(),
      returned' = returned,
      match judged {
        | Applies => all {
          store(sources.set(d.machine, applied), replica.set(d.machine, held)),
          requests' = requests,
        }
        | Outdated => all {
          replica' = replica,
          sources' = sources,
          requests' = requests,
          unchangedStore,
        }
        | Resyncs(asked) => all {
          replica' = replica,
          unchangedStore,
          sources' = sources.set(d.machine, { ...s, awaiting: true }),
          requests' = if (s.awaiting) requests else requests.append(asked),
        }
      },
    },
    open' = open, listed' = listed, sent' = sent,
    pending' = pending,
    unchangedHub,
  }

  // The member's session takes the oldest news, a listing: it drops each
  // machine the listing leaves out and asks for a snapshot of each it newly
  // lists.
  action receiveListing = all {
    open,
    news.length() > 0,
    not(isDelivery(news.head())),
    val sent = sentOf(news.head())
    val l = sent.listing
    all {
      news' = news.tail(),
      returned' = MACHINES.mapBy(m =>
        val was = sources.get(m).listed and sources.get(m).reach == Online
        val now = m.in(l.members) and l.reach.get(m) == Online
        if (now and not(was)) { log: sent.log, sequence: sent.through.get(m) }
        else returned.get(m)),
      store(
        MACHINES.mapBy(m =>
          if (not(m.in(l.members))) UNLISTED
          else if (sources.get(m).listed) settle({ ...sources.get(m), reach: l.reach.get(m) })
          else { ...UNLISTED, listed: true, reach: l.reach.get(m), awaiting: true }),
        MACHINES.mapBy(m => if (m.in(l.members)) replica.get(m) else 0)),
      val asking = ORDER.select(m => m.in(l.members) and not(sources.get(m).listed))
      requests' = requests.concat(asking.foldl([], (asked, m) =>
        asked.append({ machine: m, snapshot: true, cursor: NO_CURSOR }))),
    },
    open' = open, listed' = listed, sent' = sent,
    pending' = pending,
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
      comeBack(m, v),
      tick,
      loseLink,
      openLink,
      restartHub,
      restartMember,
      mark,
      answer,
      receive,
      receiveListing,
      forward,
      list,
    }
  }

  // Nothing waits on the link.
  val quiet = open and requests == [] and news == [] and listed == listing and not(pending)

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

  // A member counts a machine current only once it holds the machine's
  // records from when the hub last listed it online after it was not, so a
  // machine back from an outage is not current with the records from
  // before it.
  val currentSinceOnline = MACHINES.forall(m => sources.get(m).freshness == Current implies
    val s = sources.get(m)
    s.cursor.log != returned.get(m).log or s.cursor.sequence >= returned.get(m).sequence)

  // The store holds each machine's record with the cursor the session
  // resumes it from, so no crash leaves a cursor ahead of its record, and
  // the time a stale record was last current. While the record is current,
  // the stored time only trails.
  val storeAgrees = MACHINES.forall(m =>
    val s = sources.get(m)
    val kept = stored.get(m)
    all {
      kept.held == (s.cursor.log != 0),
      kept.cursor == s.cursor,
      kept.value == replica.get(m),
      kept.held implies match s.freshness {
        | Stale(since) => kept.lastCurrent == since
        | Current => kept.lastCurrent <= now
        | Unknown => false
      },
    })

  val invariants = all {
    heldListed, quietAgrees, currentReached, quietFreshness, currentSinceOnline, storeAgrees
  }

  // A restarted daemon asks only for what followed its stored records, and
  // counts them stale since it last recorded them as current.
  run restartResumesFromTheStoreTest =
    init
      .then(openLink)
      .then(receiveListing)
      .then(join("m1"))
      .then(list)
      .then(receiveListing)
      .then(change("m1", 1))
      .then(answer)
      .then(receive)
      .then(tick)
      .then(mark)
      .then(tick)
      .then(restartMember)
      .then(all {
        assert(replica.get("m1") == 1 and sources.get("m1").freshness == Stale(1)),
        change("m1", 2),
      })
      .then(openLink)
      .then(all { assert(not(requests.head().snapshot)), receiveListing })
      .then(all { assert(sources.get("m1").freshness == Stale(1)), answer })
      .then(all { assert(deliveryOf(news.head()).changed), receive })
      .then(all {
        assert(quiet and replica.get("m1") == 2 and sources.get("m1").freshness == Current),
        tick,
      })

  // A machine that left the network while the daemon was down goes with
  // the first listing.
  run restartDropsADepartedMachineTest =
    init
      .then(openLink)
      .then(receiveListing)
      .then(join("m1"))
      .then(list)
      .then(receiveListing)
      .then(change("m1", 1))
      .then(answer)
      .then(receive)
      .then(restartMember)
      .then(leave("m1"))
      .then(openLink)
      .then(all { assert(replica.get("m1") == 1), receiveListing })
      .then(all {
        assert(replica.get("m1") == 0 and not(stored.get("m1").held)),
        tick,
      })

  // A cursor below the hub's expiry point takes a snapshot, so the member
  // drops a record whose removal marker the hub forgot.
  run forgottenRemovalTakesSnapshotTest =
    init
      .then(openLink)
      .then(receiveListing)
      .then(join("m1"))
      .then(list)
      .then(receiveListing)
      .then(answer)
      .then(receive)
      .then(change("m1", 1))
      .then(forward)
      .then(receive)
      .then(loseLink)
      .then(change("m1", 0))
      .then(expire("m1"))
      .then(openLink)
      .then(receiveListing)
      .then(answer)
      .then(all { assert(deliveryOf(news.head()).snapshot), receive })
      .then(all { assert(quiet and replica.get("m1") == 0), tick })

  // A removal marker the hub forgets before it forwards the removal makes
  // the forward a snapshot, so the member drops the record.
  run forwardAfterExpiryTakesSnapshotTest =
    init
      .then(openLink)
      .then(receiveListing)
      .then(join("m1"))
      .then(list)
      .then(receiveListing)
      .then(answer)
      .then(receive)
      .then(change("m1", 1))
      .then(forward)
      .then(receive)
      .then(change("m1", 0))
      .then(expire("m1"))
      .then(forward)
      .then(all { assert(deliveryOf(news.head()).snapshot), receive })
      .then(all { assert(quiet and replica.get("m1") == 0), tick })

  // A machine back from an outage is listed online only after the hub
  // forwarded the records it brought back, so the member never counts it
  // current with the records from before.
  run aReturnIsForwardedBeforeItsListingTest =
    init
      .then(openLink)
      .then(receiveListing)
      .then(join("m1"))
      .then(list)
      .then(receiveListing)
      .then(answer)
      .then(receive)
      .then(change("m1", 1))
      .then(forward)
      .then(receive)
      .then(goAway("m1"))
      .then(list)
      .then(receiveListing)
      .then(comeBack("m1", 2))
      .then(all { assert(pending), list })
      .then(all { assert(isDelivery(news.head())), receive })
      .then(receiveListing)
      .then(all {
        assert(quiet and replica.get("m1") == 2 and sources.get("m1").freshness == Current),
        tick,
      })
}
