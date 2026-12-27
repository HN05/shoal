// How a space hears once of what a watch saw of an entity, across
// completions, their undo, removals, restores and restarts of the daemon.
//
// A look reads the entity, then records what it read in one transaction.
// Between the two, the space can be done, its completion undone and the
// watch saved anew. It can also be removed and restored.
//
// A removal keeps what the watch has beside the removal record. A restore
// takes that record first and gives the space its watch once it has its
// links again. The daemon can end between the two.
//
// Retention keeps an event far longer than a look takes, so events expire
// here only while nothing reads for the space and no look runs.
module saved_watches {
  type Access = Reads | Refused | Unknown

  // A restore took the removal record of a reopened space and has yet to
  // give it its watch.
  type Presence = Live | Removed | Reopened

  // A change that waits for the space.
  type Change = Happened(int) | Gap | Added | AccessLost

  // `changes` are the numbers of the changes the alert tells of, and `shown`
  // the events its text names.
  type Alert = { changes: Set[int], shown: Set[int] }
  type Told = Nothing | Unread(Alert) | Heard(Alert)

  // The watch read the events up to `cursor`. It is `behind` when nothing
  // read the entity since a suspension.
  type Member = { cursor: int, behind: bool }
  type Followed = NoMember | Follows(Member)

  // `suspended` counts the completions since the watch was last read.
  type Watch = { id: int, begun: bool, suspended: int }
  type Saved = NoWatch | Watching(Watch)

  // Nothing `answered` where the path could not be read.
  type Read = { watch: Saved, last: int, expired: int, access: Access, answered: bool }
  type Look = NoLook | Looking(Read)

  // Alerts name fewer events than would be left out of one for its length.
  pure val WAITING = 10

  // The entity. Its events have the numbers up to `happened`, of which those
  // up to `expired` are deleted.
  var happened: int
  var expired: int
  var access: Access

  var done: bool
  var presence: Presence
  // Whether nothing takes an alert for the space.
  var deaf: bool

  // What the daemon stores, for the space or beside its removal record.
  var watch: Saved
  var member: Followed
  var waiting: int -> Change
  var number: int
  var told: Told
  var catchingUp: bool

  // The look in progress, which a restart loses.
  var look: Look

  // What the checks remember. `heard` are the events the space read.
  // `owed` are those the watch read and has to tell of, and `lost` those that
  // expired before it read them. `gaps` are those a gap stands for.
  var ids: int
  var heard: Set[int]
  var repeated: bool
  var owed: Set[int]
  var lost: Set[int]
  var gaps: Set[int]
  // The catch-ups the space was sent since it was last done or removed.
  var catchUps: int
  // The newest event as its completion was last undone or its last restore
  // ended.
  var undone: int

  pure def suspended(w: Saved): bool = match w {
    | NoWatch => false
    | Watching(it) => it.suspended > 0
  }

  pure def isUnread(t: Told): bool = match t {
    | Unread(_) => true
    | _ => false
  }

  pure def events(changes: int -> Change): Set[int] =
    changes.keys().map(n => match changes.get(n) {
      | Happened(e) => Set(e)
      | _ => Set()
    }).flatten()

  pure def without(changes: int -> Change, numbers: Set[int]): int -> Change =
    changes.keys().exclude(numbers).mapBy(n => changes.get(n))

  pure def max(a: int, b: int): int = if (a > b) a else b

  // `changes` with `new` after them, numbered from `from`.
  pure def numbered(changes: int -> Change, new: List[Change], from: int): int -> Change =
    new.indices().fold(changes, (sum, i) => sum.put(from + i, new[i]))

  type Seen = {
    member: Followed, changes: List[Change],
    owed: Set[int], lost: Set[int], gap: bool
  }

  // What a read changes of what the watch `w` last saw.
  pure def see(w: Watch, before: Followed, read: Read): Seen = {
    pure val first = Follows({ cursor: read.last, behind: false })
    pure val nothing =
      { member: before, changes: [], owed: Set(), lost: Set(), gap: false }
    if (not(read.answered)) nothing
    else match before {
      | NoMember =>
        if (read.access != Reads) nothing
        else { ...nothing, member: first, changes: if (w.begun) [Added] else [] }
      | Follows(m) => match read.access {
        | Unknown =>
          { ...nothing, member: Follows({ ...m, behind: m.behind or w.suspended > 0 }) }
        | Refused => { ...nothing, member: NoMember, changes: [AccessLost] }
        | Reads => {
          pure val from = max(m.cursor, read.expired)
          pure val new = range(from + 1, read.last + 1).foldl([], (l, e) => l.append(Happened(e)))
          pure val gap = (m.behind or w.suspended > 0) and read.expired > m.cursor
          {
            member: first,
            changes: if (gap) new.append(Gap) else new,
            owed: (from + 1).to(read.last),
            lost: (m.cursor + 1).to(from),
            gap: gap,
          }
        }
      }
    }
  }

  action init = all {
    happened' = 0,
    expired' = 0,
    access' = Reads,
    done' = false,
    presence' = Live,
    deaf' = false,
    watch' = NoWatch,
    member' = NoMember,
    waiting' = Map(),
    number' = 1,
    told' = Nothing,
    catchingUp' = false,
    look' = NoLook,
    ids' = 0,
    heard' = Set(),
    repeated' = false,
    owed' = Set(),
    lost' = Set(),
    gaps' = Set(),
    catchUps' = 0,
    undone' = 0,
  }

  action sameEntity = all { happened' = happened, expired' = expired, access' = access }
  action sameSpace = all {
    done' = done, presence' = presence, deaf' = deaf, undone' = undone,
  }
  action sameWatch = all { watch' = watch, member' = member, ids' = ids }
  action sameChanges = all { waiting' = waiting, number' = number }
  action sameTold = all {
    told' = told, catchingUp' = catchingUp, catchUps' = catchUps,
    heard' = heard, repeated' = repeated,
  }
  action sameOwed = all { owed' = owed, lost' = lost, gaps' = gaps }
  action sameStore = all { sameWatch, sameChanges, sameTold, sameOwed }

  // Whether nothing reads for the space or tells it of anything.
  val away = done or presence != Live

  val unheard = {
    val unread = match member {
      | NoMember => 0
      | Follows(m) => happened - m.cursor
    }
    unread + waiting.keys().size()
  }

  action happen = all {
    unheard < WAITING,
    happened' = happened + 1,
    expired' = expired,
    access' = access,
    sameSpace, sameStore,
    look' = look,
  }

  action expire = all {
    away,
    look == NoLook,
    expired < happened,
    happened' = happened,
    expired' = happened,
    access' = access,
    sameSpace, sameStore,
    look' = look,
  }

  action turnAccess(now: Access): bool = all {
    now != access,
    happened' = happened,
    expired' = expired,
    access' = now,
    sameSpace, sameStore,
    look' = look,
  }

  action turnDeaf(now: bool): bool = all {
    now != deaf,
    deaf' = now,
    done' = done,
    presence' = presence,
    undone' = undone,
    sameEntity, sameStore,
    look' = look,
  }

  // Nothing would tell a done space of changes, so it saves no watch.
  action save = all {
    not(away),
    watch == NoWatch,
    watch' = Watching({ id: ids + 1, begun: false, suspended: 0 }),
    ids' = ids + 1,
    member' = NoMember,
    sameEntity, sameSpace, sameChanges, sameTold, sameOwed,
    look' = look,
  }

  // An explicit unwatch forgets what waits, but an alert already sent stays.
  action unwatch = all {
    presence == Live,
    watch != NoWatch,
    watch' = NoWatch,
    ids' = ids,
    member' = NoMember,
    waiting' = Map(),
    number' = number,
    owed' = Set(),
    lost' = Set(),
    gaps' = Set(),
    sameEntity, sameSpace, sameTold,
    look' = look,
  }

  action beginLook(answered: bool): bool = all {
    look == NoLook,
    not(away),
    watch != NoWatch,
    look' = Looking({
      watch: watch, last: happened, expired: expired, access: access, answered: answered,
    }),
    sameEntity, sameSpace, sameStore,
  }

  action begin = beginLook(true)

  action beginUnanswered = beginLook(false)

  // The space is told of `all`, unless it has yet to read what it was told
  // last or nothing can be decided.
  action tell(changes: int -> Change, by: Access, catching: bool): bool = {
    val left = match told {
      | Heard(alert) => changes.without(alert.changes)
      | _ => changes
    }
    val nothing = left.keys() == Set() or by == Unknown
    val sent = not(isUnread(told)) and not(nothing) and not(deaf)
    all {
      waiting' = left,
      told' =
        if (isUnread(told)) told
        else if (sent) Unread({
          changes: left.keys(),
          shown: if (by == Reads) events(left) else Set(),
        })
        else Nothing,
      catchingUp' =
        if (isUnread(told)) catching
        else if (sent) false
        else catching and left.keys() != Set(),
      catchUps' = if (sent and catching) catchUps + 1 else catchUps,
    }
  }

  // A look that no longer reads what is stored records nothing.
  action record = match look {
    | NoLook => all { false, sameEntity, sameSpace, sameStore, look' = look }
    | Looking(read) => all {
      look' = NoLook,
      sameEntity, sameSpace,
      if (away or read.watch != watch) sameStore
      else match watch {
        | NoWatch => sameStore
        | Watching(w) => {
          val seen = see(w, member, read)
          val every = numbered(waiting, seen.changes, number)
          all {
            watch' = if (read.answered) Watching({ ...w, begun: true, suspended: 0 }) else watch,
            ids' = ids,
            member' = seen.member,
            number' = number + seen.changes.length(),
            tell(every, read.access, catchingUp or (read.answered and w.suspended > 0)),
            heard' = heard,
            repeated' = repeated,
            // Nothing of what the space may not read is owed.
            owed' = if (read.access == Refused) Set() else owed.union(seen.owed),
            lost' = lost.union(seen.lost),
            gaps' = if (seen.gap) gaps.union(seen.lost) else gaps,
          }
        }
      },
    }
  }

  action read = match told {
    | Unread(alert) => all {
      told' = Heard(alert),
      heard' = heard.union(alert.shown),
      repeated' = (repeated or heard.intersect(alert.shown) != Set()),
      catchingUp' = catchingUp,
      catchUps' = catchUps,
      sameEntity, sameSpace, sameWatch, sameChanges, sameOwed,
      look' = look,
    }
    | _ => all { false, sameEntity, sameSpace, sameStore, look' = look }
  }

  // The space takes back what it has not read.
  val untold = match told {
    | Heard(alert) => waiting.without(alert.changes)
    | _ => waiting
  }

  action suspend = all {
    watch' = match watch {
      | NoWatch => NoWatch
      | Watching(w) => Watching({ ...w, suspended: w.suspended + 1 })
    },
    ids' = ids,
    member' = member,
    waiting' = untold,
    told' = Nothing,
    // The look that ends this suspension catches up anew.
    catchingUp' = false,
    catchUps' = 0,
    heard' = heard,
    repeated' = repeated,
    sameEntity, sameOwed,
    look' = look,
  }

  action complete = all {
    not(away),
    done' = true,
    presence' = presence,
    deaf' = deaf,
    undone' = undone,
    suspend,
    number' = number,
  }

  // A restored space is not done. One that has no watch and nothing to hear
  // of leaves nothing.
  action remove = {
    val keeps = watch != NoWatch or untold.keys() != Set()
    all {
      presence == Live,
      done' = false,
      presence' = Removed,
      deaf' = deaf,
      undone' = undone,
      suspend,
      number' = if (keeps) number else 1,
    }
  }

  // The space is removed again before its restore ends.
  action removeAgain = all {
    presence == Reopened,
    turnPresence(Removed),
  }

  action reopen = all {
    presence == Removed,
    turnPresence(Reopened),
  }

  action giveBack = all {
    presence == Reopened,
    turnPresence(Live),
  }

  action turnPresence(now: Presence): bool = all {
    presence' = now,
    done' = done,
    deaf' = deaf,
    undone' = if (now == Live) happened else undone,
    sameEntity, sameStore,
    look' = look,
  }

  action undo = all {
    done,
    done' = false,
    presence' = presence,
    deaf' = deaf,
    undone' = happened,
    sameEntity, sameStore,
    look' = look,
  }

  // A daemon that starts again loses the look its last one made and ends
  // the restore that one began.
  action restart = all {
    look != NoLook or presence == Reopened,
    presence' = if (presence == Reopened) Live else presence,
    undone' = if (presence == Reopened) happened else undone,
    done' = done,
    deaf' = deaf,
    sameEntity, sameStore,
    look' = NoLook,
  }

  action hide = {
    nondet now = Set(Refused, Unknown).oneOf()
    all { access == Reads, turnAccess(now) }
  }

  action show = turnAccess(Reads)

  action deafen = turnDeaf(true)

  action hear = turnDeaf(false)

  // What interrupts the watch comes rarely, so that most traces get far.
  action step = any {
    any { happen, expire, show, hear, save, begin, record, read, undo, reopen, giveBack },
    any { happen, expire, show, hear, save, begin, record, read, undo, reopen, giveBack },
    any { happen, expire, show, hear, save, begin, record, read, undo, reopen, giveBack },
    any { happen, expire, show, hear, save, begin, record, read, undo, reopen, giveBack },
    any { hide, deafen, unwatch, complete, remove, removeAgain, restart, beginUnanswered },
  }

  // Nothing wakes a space that is done or removed.
  val silentWhileAway = away implies not(isUnread(told))

  val toldOnce = not(repeated)

  // Every event the watch read waits, was told or was the space's to lose.
  val nothingForgotten = {
    val unread = match told {
      | Unread(alert) => alert.shown
      | _ => Set()
    }
    owed.subseteq(events(waiting).union(heard).union(unread))
  }

  val gapsAreTold = lost.subseteq(gaps)

  val oneCatchUp = catchUps <= 1

  // The look that ends a suspension reads all that happened during it.
  val catchUpIsWhole = match member {
    | NoMember => true
    | Follows(m) => away or suspended(watch) or m.behind or m.cursor >= undone
  }

  val invariants = all {
    silentWhileAway, toldOnce, nothingForgotten, gapsAreTold, oneCatchUp,
    catchUpIsWhole,
  }

  run watching = init.then(save).then(begin).then(record)
  run lookOnce = begin.then(record)

  run suspensionTest =
    watching
      .then(happen).then(lookOnce).expect(isUnread(told)).then(begin)
      .then(complete).expect(told == Nothing and events(waiting) == Set(1))
      .then(happen).then(happen).then(restart).then(undo)
      .then(lookOnce)
      .expect(told == Unread({ changes: Set(1, 2, 3), shown: Set(1, 2, 3) }) and catchUps == 1)
      .then(read).then(lookOnce).expect(told == Nothing and heard == Set(1, 2, 3))

  run acknowledgedTest =
    watching
      .then(happen).then(lookOnce).then(read).then(complete)
      .expect(events(waiting) == Set())
      .then(undo).then(lookOnce).expect(told == Nothing)

  // A look from before the completion tells nothing after its undo.
  run staleLookTest =
    watching
      .then(happen).then(lookOnce).then(begin).then(complete).then(happen).then(undo)
      .then(record).expect(told == Nothing and suspended(watch))
      .then(lookOnce).expect(isUnread(told) and catchUps == 1)

  run expiredTest =
    watching
      .then(complete).then(happen).then(expire).then(happen).then(undo).then(lookOnce)
      .expect(events(waiting) == Set(2) and gaps == Set(1))

  // Nor does one from between two completions.
  run staleCatchUpTest =
    watching
      .then(complete).then(undo).then(begin).then(complete).then(happen).then(undo)
      .then(record).expect(suspended(watch))
      .then(lookOnce).expect(events(waiting) == Set(1) and catchUps == 1)

  // An entity nothing could read right after the undo has its gap later.
  run offlineAfterUndoTest =
    watching
      .then(complete).then(happen).then(expire).then(turnAccess(Unknown)).then(undo)
      .then(lookOnce).expect(gaps == Set())
      .then(turnAccess(Reads)).then(lookOnce).expect(gaps == Set(1) and isUnread(told))

  run redactedTest =
    watching
      .then(happen).then(lookOnce).then(complete).then(turnAccess(Refused)).then(undo)
      .then(lookOnce).expect(told == Unread({ changes: Set(1, 2), shown: Set() }))

  // A look that reads nothing tells what waited, and catches up with nothing.
  run unansweredTest =
    watching
      .then(happen).then(lookOnce).then(complete).then(happen).then(undo)
      .then(beginUnanswered).then(record)
      .expect(told == Unread({ changes: Set(1), shown: Set(1) }) and catchUps == 0)
      .then(read).then(lookOnce)
      .expect(told == Unread({ changes: Set(2), shown: Set(2) }) and catchUps == 1)

  // Nor does a catch-up that a completion cut short outlast it.
  run completedAgainTest =
    watching
      .then(deafen).then(complete).then(happen).then(undo).then(lookOnce)
      .expect(catchingUp)
      .then(complete).then(happen).then(undo).then(hear)
      .then(beginUnanswered).then(record).expect(isUnread(told) and catchUps == 0)
      .then(read).then(lookOnce).expect(isUnread(told) and catchUps == 1)

  run removedTest =
    watching
      .then(happen).then(lookOnce).then(remove)
      .expect(told == Nothing and events(waiting) == Set(1))
      .then(happen).then(reopen).then(restart)
      .then(lookOnce)
      .expect(told == Unread({ changes: Set(1, 2), shown: Set(1, 2) }) and catchUps == 1)

  // A look from before the removal tells nothing after the restore.
  run staleRemovalTest =
    watching
      .then(happen).then(begin).then(remove).then(reopen).then(giveBack)
      .then(record).expect(told == Nothing and suspended(watch))
      .then(lookOnce).expect(events(waiting) == Set(1) and catchUps == 1)

  run removedAgainTest =
    watching
      .then(happen).then(lookOnce).then(complete).then(remove).then(reopen).then(removeAgain)
      .then(reopen).then(giveBack).then(lookOnce)
      .expect(events(waiting) == Set(1) and isUnread(told))

  run refusedAlertTest =
    watching
      .then(deafen).then(happen).then(lookOnce).expect(told == Nothing and events(waiting) == Set(1))
      .then(hear).then(lookOnce).expect(isUnread(told))
}
