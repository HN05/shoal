// The polls of a linked item that a hub's machines share, as
// docs/design/links.md (Shared polls) describes them: what each machine
// announces, the hub's relay of rosters and reads, each machine's view of
// them, and whose turn it is to read. Each action names the code it models:
// `SharedPolls` in `crates/shoal-daemon-base/src/shared_polls.rs`, `turn`
// in `crates/shoal-links/src/wait/turns.rs`, the background poll in
// `crates/shoal-links/src/wait/sharing.rs`, the hub's `Relay` in
// `crates/shoal-hub/src/polls/relay.rs` and the links in
// `crates/shoal-hub/src/polls.rs`.
//
// One item, which some machines follow; the others may poll its forge.
// Reads take time, and the hub's news reaches each machine through a queue
// of its own, so the simulator tries reads that cross, news that arrives
// late, logins the forge withdraws and links that drop meanwhile. The
// machines' clocks agree: a read carries its age, which each machine counts
// back on its own clock, as the unit tests check.
module polls {
  pure val MACHINES = Set("a", "b", "c")
  // The order the fixed hash ranks the machines in.
  pure val ORDER = Map("a" -> 0, "b" -> 1, "c" -> 2)
  pure val INTERVAL = 2
  // No time: no read in flight, none recorded, or the item not wanted yet.
  pure val NEVER = -1
  // How long a follower may go without a read before some machine's turn
  // has come, whichever pollers failed: past the last poller's turn.
  pure val OVERDUE = INTERVAL * (MACHINES.size() + 1)

  // The connected machines that follow the item, and those that poll its
  // forge for the others, as the hub's roster lists them.
  type Roster = { followers: Set[str], pollers: Set[str] }

  // A read a machine shares (`SharedRead`): whole or failed.
  type Shared = { by: str, began: int, whole: bool }

  // What the hub writes on a machine's stream (`PollNews`).
  type News = RosterNews(Roster) | ReadNews(Shared)

  // The latest whole read a machine knows of (`Latest`).
  type Latest = NoLatest | Whole({ began: int, received: int })

  type Turn = Read | Take | Wait

  // A machine's side of the shared polls (`Joined`), while its link is
  // open.
  type View = {
    joined: bool,
    roster: Roster,
    latest: Latest,
    // The machines whose reads failed since the latest whole read.
    failed: Set[str],
    // When the machine first wanted the item read without a whole read.
    wanted: int,
  }

  type State = {
    now: int,
    // The machines whose spaces follow the item, and those with a login
    // of their own on its forge.
    follows: Set[str],
    logins: Set[str],
    // The machines whose forge limits every request or lately refused
    // their login.
    withdrawn: Set[str],
    // The machines whose link to the hub is open.
    connected: Set[str],
    // The hub's latest whole read, begun at NEVER without one.
    hubLatest: Shared,
    queue: str -> List[News],
    view: str -> View,
    // When the newest whole read each machine made or took began, which
    // outlives its link (`Polls::newest`).
    newest: str -> int,
    // When each machine's read in flight began.
    reading: str -> int,
    // When the read began whose snapshot each follower recorded last.
    recorded: str -> int,
    // A follower recorded a read that began before one it recorded.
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

  // ---- What the machines announce

  // `Account::polled_hosts`: a login of its own, which the forge neither
  // limits nor refused lately.
  pure def polling(s: State, m: str): bool =
    s.logins.contains(m) and not(s.withdrawn.contains(m))

  // `Relay::roster`: what the connected machines announced.
  pure def rosterOf(s: State): Roster = {
    followers: s.connected.filter(m => s.follows.contains(m)),
    pollers: s.connected.filter(m => polling(s, m)),
  }

  // `Relay::takes`: the reads another machine made reach the machines that
  // follow the item or poll its forge.
  pure def takesRead(s: State, m: str, by: str): bool =
    m != by and s.connected.contains(m) and (s.follows.contains(m) or polling(s, m))

  pure def sentTo(queue: str -> List[News], receivers: Set[str], news: News): str -> List[News] =
    queue.keys().mapBy(m => if (receivers.contains(m)) queue.get(m).append(news) else queue.get(m))

  // `State::forget_unfollowed`: the hub keeps no read of an item that no
  // connected machine follows.
  pure def forgotten(s: State): State =
    if (s.connected.exists(m => s.follows.contains(m))) s else { ...s, hubLatest: NO_READ }

  // ---- A machine's view (`SharedPolls`)

  // `Joined::take_roster`: an item no machine follows loses its reads.
  pure def rosterTaken(v: View, r: Roster): View =
    if (r.followers.size() == 0) { ...LEFT, joined: v.joined, roster: r }
    else { ...v, roster: r }

  pure def latestBegan(l: Latest): int = match l {
    | NoLatest => NEVER
    | Whole(w) => w.began
  }

  pure def later(a: int, b: int): int = if (a > b) a else b

  // `Joined::take_read`: a read that began before the latest or the newest
  // whole read tells nothing newer.
  pure def readTaken(v: View, r: Shared, now: int, newest: int): View =
    if (r.began < later(latestBegan(v.latest), newest)) v
    else if (r.whole) { ...v,
      latest: Whole({ began: r.began, received: now }),
      failed: Set(),
      wanted: NEVER,
    }
    else { ...v, failed: v.failed.union(Set(r.by)) }

  // `SharedPolls::take`: `m` takes `news`, and notes the whole read it
  // keeps as its newest.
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

  // `Joined::machines`: the roster, with the machine's own entry as it
  // announces it now.
  pure def followersSeen(s: State, m: str): Set[str] =
    s.view.get(m).roster.followers.exclude(Set(m))
      .union(if (s.follows.contains(m)) Set(m) else Set())

  pure def pollersSeen(s: State, m: str): Set[str] =
    s.view.get(m).roster.pollers.exclude(Set(m))
      .union(if (polling(s, m)) Set(m) else Set())

  // ---- Whose turn it is (`turn`, `ranking`)

  // Whether `p` ranks ahead of `q`: failed pollers last, followers first,
  // then the fixed hash.
  pure def ahead(failed: Set[str], followers: Set[str], p: str, q: str): bool =
    if (failed.contains(p) != failed.contains(q)) failed.contains(q)
    else if (followers.contains(p) != followers.contains(q)) followers.contains(p)
    else ORDER.get(p) < ORDER.get(q)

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
    // A failure since the latest whole read, which a follower reports.
    else if (v.failed.size() > 0) Take
    else match v.latest {
      | NoLatest => Wait
      | Whole(_) => Take
    }
  }

  // `followed_elsewhere`: a machine that polls the forge reads the item
  // for the others that follow it.
  pure def forOthers(s: State, m: str): bool =
    not(s.follows.contains(m)) and polling(s, m)
      and followersSeen(s, m).exclude(Set(m)).size() > 0

  // A follower records the snapshot of a read that began at `began`.
  pure def recordedBy(s: State, m: str, began: int): State = { ...s,
    recorded: s.recorded.set(m, began),
    regressed: s.regressed or began < s.recorded.get(m),
  }

  // `Relay::share`: the hub keeps the whole read that began last, and
  // passes every read on.
  pure def relayed(s: State, r: Shared): State =
    if (not(s.connected.exists(m => s.follows.contains(m)))) s
    else { ...s,
      hubLatest: if (r.whole and r.began >= s.hubLatest.began) r else s.hubLatest,
      queue: sentTo(s.queue, s.connected.filter(m => takesRead(s, m, r.by)), ReadNews(r)),
    }

  // `Relay::report`: a connected machine's new announcement reaches every
  // connected machine, and the machine takes the latest read when it newly
  // takes the item's reads.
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

  // ---- Actions

  action tick = st' = { ...st, now: st.now + 1 }

  // `share_polls`: the link opens, the machine joins and follows the hub's
  // news, which begins with the roster and the latest read it takes.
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

  // The link ends: the machine leaves (`Leaving`), and the hub drops what
  // it announced (`Relay::leave`).
  action disconnect(m: str): bool = all {
    st.connected.contains(m),
    val s = forgotten({ ...st, connected: st.connected.exclude(Set(m)) })
    st' = { ...s,
      view: s.view.set(m, LEFT),
      queue: sentTo(s.queue.set(m, List()), s.connected, RosterNews(rosterOf(s))),
    }
  }

  // The forge limits every request of the machine or refuses its login,
  // which withdraws it as a poller (`Memory::reads_for_others`).
  action withdraw(m: str): bool = all {
    polling(st, m),
    st' = announced({ ...st, withdrawn: st.withdrawn.union(Set(m)) }, m, false),
  }

  action restore(m: str): bool = all {
    st.withdrawn.contains(m),
    val s = { ...st, withdrawn: st.withdrawn.exclude(Set(m)) }
    st' = announced(s, m, not(s.follows.contains(m))),
  }

  // `SharedPolls::take`: the machine takes the next news on its stream.
  action deliver(m: str): bool = all {
    st.queue.get(m).length() > 0,
    val news = st.queue.get(m).head()
    st' = tookNews({ ...st, queue: st.queue.set(m, st.queue.get(m).tail()) }, m, news),
  }

  // The background poll (`take_turns`, `poll_for_others`): the machine
  // notes when it first wanted the item read, then starts a read on its
  // turn, or a follower takes the latest read: a failure since the latest
  // whole read, which it reports and records no snapshot of, or that whole
  // read. A machine whose link is down reads its own items.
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

  // `read_item_activity`: the read ends, whole or failed, and the machine
  // shares it while its link is open (`share_read`), noting a whole read
  // as its newest either way. A follower records a whole read as its own.
  action finishRead(m: str, whole: bool): bool = all {
    st.reading.get(m) != NEVER,
    val r = { by: m, began: st.reading.get(m), whole: whole }
    val s = { ...st, reading: st.reading.set(m, NEVER) }
    val shared = if (s.view.get(m).joined) relayed(tookNews(s, m, ReadNews(r)), r)
      else if (whole) { ...s, newest: s.newest.set(m, later(s.newest.get(m), r.began)) }
      else s
    st' = if (whole and s.follows.contains(m)) recordedBy(shared, m, r.began) else shared,
  }

  // Every machine takes all the news on its stream, for the tests.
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

  // ---- Invariants

  // A follower never records a read older than one it recorded, whichever
  // order the reads of two machines reach it in.
  val neverRegresses = not(st.regressed)

  // Once a machine took all its news, it waits only on pollers that are
  // still connected and polling.
  val waitsOnlyOnLivePollers = st.connected.forall(m =>
    st.queue.get(m).length() == 0 implies pollersSeen(st, m).subseteq(rosterOf(st).pollers))

  // How long `m` has gone without a whole read, past OVERDUE.
  pure def overdue(s: State, m: str): bool = {
    val v = s.view.get(m)
    match v.latest {
      | NoLatest => v.wanted != NEVER and s.now >= v.wanted + OVERDUE
      | Whole(l) => s.now >= l.received + INTERVAL + OVERDUE
    }
  }

  // Activity is delayed, never lost: once the news settled and no read is
  // in flight, an item every reader has gone too long without is some
  // reader's turn, whichever failures each heard of.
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

  // ---- Tests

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

  // A follower without a login hears of its poller's failure, which it
  // reports, instead of waiting for a read that does not come.
  run aFollowerTakesThePollersFailureTest =
    initWith(Set("a"), Set("b"))
      .then(connect("a"))
      .then(connect("b"))
      .then(settle)
      .then(poll("b"))
      .then(finishRead("b", false))
      .then(settle)
      .expect(turnOf(st, "a") == Take and st.recorded.get("a") == NEVER)

  // Each poller missed the other's failure, so each ranks the other first:
  // both still get their turn.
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
