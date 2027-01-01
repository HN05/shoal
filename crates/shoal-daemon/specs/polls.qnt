module polls {
  pure val MACHINES = Set("a", "b", "c")
  pure val ORDER = Map("a" -> 0, "b" -> 1, "c" -> 2)
  pure val INTERVAL = 2
  pure val NEVER = -1
  pure val OVERDUE = INTERVAL * (MACHINES.size() + 1)

  type Roster = { followers: Set[str], pollers: Set[str] }

  // Models `SharedRead`.
  type Shared = { by: str, began: int, whole: bool }

  // Models `PollNews`.
  type News = RosterNews(Roster) | ReadNews(Shared)

  type Latest = NoLatest | Whole({ began: int, received: int })

  type Turn = Read | Take | Wait

  // Models `Joined`.
  type View = {
    joined: bool,
    roster: Roster,
    latest: Latest,
    failed: Set[str],
    wanted: int,
  }

  type State = {
    now: int,
    follows: Set[str],
    logins: Set[str],
    withdrawn: Set[str],
    connected: Set[str],
    hubLatest: Shared,
    queue: str -> List[News],
    view: str -> View,
    // Models `Polls::newest`.
    newest: str -> int,
    reading: str -> int,
    recorded: str -> int,
    regressed: bool,
  }

  var st: State

  pure val NO_ROSTER: Roster = { followers: Set(), pollers: Set() }
  pure val LEFT: View = {
    joined: false,
    roster: NO_ROSTER,
    latest: NoLatest,
    failed: Set(),
    wanted: NEVER,
  }
  pure val NO_READ: Shared = { by: "", began: NEVER, whole: true }

  action initWith(follows: Set[str], logins: Set[str]): bool = st' = {
    now: 0,
    follows: follows,
    logins: logins,
    withdrawn: Set(),
    connected: Set(),
    hubLatest: NO_READ,
    queue: MACHINES.mapBy(_ => List()),
    view: MACHINES.mapBy(_ => LEFT),
    newest: MACHINES.mapBy(_ => NEVER),
    reading: MACHINES.mapBy(_ => NEVER),
    recorded: MACHINES.mapBy(_ => NEVER),
    regressed: false,
  }

  action init = {
    nondet follows = MACHINES.powerset().oneOf()
    nondet logins = MACHINES.powerset().oneOf()
    initWith(follows, logins)
  }


  // Models `Account::polled_hosts`.
  pure def polling(s: State, m: str): bool =
    s.logins.contains(m) and not(s.withdrawn.contains(m))

  // Models `Relay::roster`.
  pure def rosterOf(s: State): Roster = {
    followers: s.connected.filter(m => s.follows.contains(m)),
    pollers: s.connected.filter(m => polling(s, m)),
  }

  // Models `Relay::takes`.
  pure def takesRead(s: State, m: str, by: str): bool =
    m != by and s.connected.contains(m) and (s.follows.contains(m) or polling(s, m))

  pure def sentTo(queue: str -> List[News], receivers: Set[str], news: News): str -> List[News] =
    queue.keys().mapBy(m => if (receivers.contains(m)) queue.get(m).append(news) else queue.get(m))

  // Models `State::forget_unfollowed`.
  pure def forgotten(s: State): State =
    if (s.connected.exists(m => s.follows.contains(m))) s else { ...s, hubLatest: NO_READ }

  // Models `Joined::take_roster`.
  pure def rosterTaken(v: View, r: Roster): View =
    if (r.followers.size() == 0) { ...LEFT, joined: v.joined, roster: r }
    else { ...v, roster: r }

  pure def latestBegan(l: Latest): int = match l {
    | NoLatest => NEVER
    | Whole(w) => w.began
  }

  pure def later(a: int, b: int): int = if (a > b) a else b

  // Models `Joined::take_read`.
  pure def readTaken(v: View, r: Shared, now: int, newest: int): View =
    if (r.began < later(latestBegan(v.latest), newest)) v
    else if (r.whole) { ...v,
      latest: Whole({ began: r.began, received: now }),
      failed: Set(),
      wanted: NEVER,
    }
    else { ...v, failed: v.failed.union(Set(r.by)) }

  // Models `SharedPolls::take`.
  pure def tookNews(s: State, m: str, news: News): State = {
    val newest = s.newest.get(m)
    val v = match news {
      | RosterNews(r) => rosterTaken(s.view.get(m), r)
      | ReadNews(r) => readTaken(s.view.get(m), r, s.now, newest)
    }
    { ...s,
      view: s.view.set(m, v),
      newest: s.newest.set(m, later(newest, latestBegan(v.latest))),
    }
  }

  // Models `Joined::machines`.
  pure def followersSeen(s: State, m: str): Set[str] =
    s.view.get(m).roster.followers.exclude(Set(m))
      .union(if (s.follows.contains(m)) Set(m) else Set())

  pure def pollersSeen(s: State, m: str): Set[str] =
    s.view.get(m).roster.pollers.exclude(Set(m))
      .union(if (polling(s, m)) Set(m) else Set())

  // Models `ranking`.
  pure def ahead(failed: Set[str], followers: Set[str], p: str, q: str): bool =
    if (failed.contains(p) != failed.contains(q)) failed.contains(q)
    else if (followers.contains(p) != followers.contains(q)) followers.contains(p)
    else ORDER.get(p) < ORDER.get(q)

  // Models `turn`.
  pure def turnOf(s: State, m: str): Turn = {
    val v = s.view.get(m)
    val pollers = pollersSeen(s, m)
    val rank = pollers.filter(p => ahead(v.failed, followersSeen(s, m), p, m)).size()
    val base = match v.latest {
      | NoLatest => v.wanted
      | Whole(l) => l.received + INTERVAL
    }
    val due = pollers.contains(m) and s.now + INTERVAL / 2 >= base + INTERVAL * rank
    if (pollers.size() == 0 or due) Read
    else if (v.failed.size() > 0) Take
    else match v.latest {
      | NoLatest => Wait
      | Whole(_) => Take
    }
  }

  // Models `followed_elsewhere`.
  pure def forOthers(s: State, m: str): bool =
    not(s.follows.contains(m)) and polling(s, m)
      and followersSeen(s, m).exclude(Set(m)).size() > 0

  pure def recordedBy(s: State, m: str, began: int): State = { ...s,
    recorded: s.recorded.set(m, began),
    regressed: s.regressed or began < s.recorded.get(m),
  }

  // Models `Relay::share`.
  pure def relayed(s: State, r: Shared): State =
    if (not(s.connected.exists(m => s.follows.contains(m)))) s
    else { ...s,
      hubLatest: if (r.whole and r.began >= s.hubLatest.began) r else s.hubLatest,
      queue: sentTo(s.queue, s.connected.filter(m => takesRead(s, m, r.by)), ReadNews(r)),
    }

  // Models `Relay::report`.
  pure def announced(s: State, m: str, newlyTakes: bool): State =
    if (not(s.connected.contains(m))) s
    else {
      val f = forgotten(s)
      val withRoster = sentTo(f.queue, f.connected, RosterNews(rosterOf(f)))
      val latest = newlyTakes and f.hubLatest.began != NEVER and f.hubLatest.by != m
      { ...f,
        queue: if (latest) withRoster.set(m, withRoster.get(m).append(ReadNews(f.hubLatest)))
          else withRoster,
      }
    }


  action tick = st' = { ...st, now: st.now + 1 }

  // Models `share_polls`.
  action connect(m: str): bool = all {
    not(st.connected.contains(m)),
    val s = forgotten({ ...st, connected: st.connected.union(Set(m)) })
    val roster = RosterNews(rosterOf(s))
    val first = if (s.hubLatest.began != NEVER and takesRead(s, m, s.hubLatest.by))
      [roster, ReadNews(s.hubLatest)] else [roster]
    st' = { ...s,
      view: s.view.set(m, { ...LEFT, joined: true }),
      queue: sentTo(s.queue.set(m, first), s.connected.exclude(Set(m)), roster),
    }
  }

  // Models `Leaving`, `Relay::leave`.
  action disconnect(m: str): bool = all {
    st.connected.contains(m),
    val s = forgotten({ ...st, connected: st.connected.exclude(Set(m)) })
    st' = { ...s,
      view: s.view.set(m, LEFT),
      queue: sentTo(s.queue.set(m, List()), s.connected, RosterNews(rosterOf(s))),
    }
  }

  // Models `Memory::reads_for_others`.
  action withdraw(m: str): bool = all {
    polling(st, m),
    st' = announced({ ...st, withdrawn: st.withdrawn.union(Set(m)) }, m, false),
  }

  action restore(m: str): bool = all {
    st.withdrawn.contains(m),
    val s = { ...st, withdrawn: st.withdrawn.exclude(Set(m)) }
    st' = announced(s, m, not(s.follows.contains(m))),
  }

  // Models `SharedPolls::take`.
  action deliver(m: str): bool = all {
    st.queue.get(m).length() > 0,
    val news = st.queue.get(m).head()
    st' = tookNews({ ...st, queue: st.queue.set(m, st.queue.get(m).tail()) }, m, news),
  }

  // Models `take_turns`, `poll_for_others`.
  action poll(m: str): bool = all {
    st.reading.get(m) == NEVER,
    val v = st.view.get(m)
    val wanted = if (v.joined and latestBegan(v.latest) == NEVER and v.wanted == NEVER) st.now
      else v.wanted
    val s = { ...st, view: st.view.set(m, { ...v, wanted: wanted }) }
    val follower = s.follows.contains(m)
    val turn = if (v.joined) turnOf(s, m) else Read
    st' = if ((follower or (v.joined and forOthers(s, m))) and turn == Read)
      { ...s, reading: s.reading.set(m, s.now) }
      else if (follower and turn == Take and v.failed.size() == 0)
        recordedBy(s, m, latestBegan(v.latest))
      else s,
  }

  // Models `read_item_activity`, `share_read`.
  action finishRead(m: str, whole: bool): bool = all {
    st.reading.get(m) != NEVER,
    val r = { by: m, began: st.reading.get(m), whole: whole }
    val s = { ...st, reading: st.reading.set(m, NEVER) }
    val shared = if (s.view.get(m).joined) relayed(tookNews(s, m, ReadNews(r)), r)
      else if (whole) { ...s, newest: s.newest.set(m, later(s.newest.get(m), r.began)) }
      else s
    st' = if (whole and s.follows.contains(m)) recordedBy(shared, m, r.began) else shared,
  }

  action settle = {
    val taken = MACHINES.fold(st, (s, m) => s.queue.get(m).foldl(s, (t, news) => tookNews(t, m, news)))
    st' = { ...taken, queue: MACHINES.mapBy(_ => List()) }
  }

  action step = any {
    tick,
    nondet m = MACHINES.oneOf()
    nondet whole = Set(true, false).oneOf()
    any {
      connect(m),
      disconnect(m),
      withdraw(m),
      restore(m),
      deliver(m),
      poll(m),
      finishRead(m, whole),
    }
  }


  val neverRegresses = not(st.regressed)

  val waitsOnlyOnLivePollers = st.connected.forall(m =>
    st.queue.get(m).length() == 0 implies pollersSeen(st, m).subseteq(rosterOf(st).pollers))

  pure def overdue(s: State, m: str): bool = {
    val v = s.view.get(m)
    match v.latest {
      | NoLatest => v.wanted != NEVER and s.now >= v.wanted + OVERDUE
      | Whole(l) => s.now >= l.received + INTERVAL + OVERDUE
    }
  }

  val someoneReadsAnOverdueItem = {
    val quiet = MACHINES.forall(m => st.queue.get(m).length() == 0 and st.reading.get(m) == NEVER)
    val readers = st.connected.filter(m => st.follows.contains(m) or forOthers(st, m))
    (quiet and readers.exists(m => st.follows.contains(m)) and readers.forall(m => overdue(st, m)))
      implies readers.exists(m => turnOf(st, m) == Read)
  }

  val invariants = and {
    neverRegresses,
    waitsOnlyOnLivePollers,
    someoneReadsAnOverdueItem,
  }


  run aFollowerWithoutALoginTakesThePollersReadTest =
    initWith(Set("a"), Set("b"))
      .then(connect("a"))
      .then(connect("b"))
      .then(settle)
      .then(poll("b"))
      .expect(st.reading.get("b") == 0)
      .then(finishRead("b", true))
      .then(settle)
      .then(poll("a"))
      .expect(st.recorded.get("a") == 0 and st.reading.get("a") == NEVER)

  run thePollerThatLeavesHandsTheItemToTheNextTest =
    initWith(Set("a"), Set("b", "c"))
      .then(connect("a"))
      .then(connect("b"))
      .then(connect("c"))
      .then(settle)
      .then(poll("c"))
      .expect(st.reading.get("c") == NEVER)
      .then(disconnect("b"))
      .then(settle)
      .then(poll("c"))
      .expect(st.reading.get("c") == 0)

  run readsThatCrossKeepTheOneThatBeganLastTest =
    initWith(Set("a"), Set("b", "c"))
      .then(connect("a"))
      .then(connect("b"))
      .then(connect("c"))
      .then(settle)
      .then(poll("b"))
      .then(poll("c"))
      .then(tick)
      .then(tick)
      .then(poll("c"))
      .expect(st.reading.get("b") == 0 and st.reading.get("c") == 2)
      .then(finishRead("c", true))
      .then(finishRead("b", true))
      .then(settle)
      .then(poll("a"))
      .expect(st.recorded.get("a") == 2 and st.hubLatest.began == 2 and invariants)

  run aFollowerTakesThePollersFailureTest =
    initWith(Set("a"), Set("b"))
      .then(connect("a"))
      .then(connect("b"))
      .then(settle)
      .then(poll("b"))
      .then(finishRead("b", false))
      .then(settle)
      .expect(turnOf(st, "a") == Take and st.recorded.get("a") == NEVER)

  run pollersThatMissedEachOthersFailuresStillReadTest =
    initWith(Set("a"), Set("b", "c"))
      .then(connect("a"))
      .then(connect("b"))
      .then(settle)
      .then(poll("b"))
      .then(finishRead("b", false))
      .then(connect("c"))
      .then(withdraw("b"))
      .then(settle)
      .then(poll("c"))
      .then(finishRead("c", false))
      .then(restore("b"))
      .then(settle)
      .expect(st.view.get("b").failed == Set("b") and st.view.get("c").failed == Set("c"))
      .then(tick)
      .then(tick)
      .then(poll("b"))
      .then(poll("c"))
      .expect(st.reading.get("b") == 2 and st.reading.get("c") == 2 and invariants)
}
