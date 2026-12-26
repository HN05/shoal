// Work that waits for the caches it needs to warm, as docs/design/queue.md
// (Work that waits for its caches) describes it. The cache `site` warms from
// the cache `base`, so its warming waits as other work does. Demand is
// derived from the consumers waiting now, never stored: `Demand::awaited` and
// `ranking/seeds.rs` in `crates/shoal-schedule` derive it, and
// `hold_back_for_warmings` in `crates/shoal-agents/src/queue/dispatch.rs`
// keeps the consumers it holds out of admission. The machine has room for
// one piece of work at once.
module warming_waits {
  type Warming = Idle | WarmingQueued | WarmingRuns
  type Run = Queued | Started | Gone
  // `until` is when its patience ends, -1 where it has no limit.
  type Consumer = { needs: Set[str], until: int, state: Run }

  pure val CACHES = Set("base", "site")
  // The caches each warming needs, for which it waits without limit.
  pure def neededBy(cache: str): Set[str] = if (cache == "site") Set("base") else Set()
  // The consumers in rank order.
  pure val RANKED = ["agent", "command"]
  pure val CONSUMERS = Set("agent", "command")
  pure val PATIENCE = 2
  pure val END = 4

  var now: int
  var warmings: str -> Warming
  var consumers: str -> Consumer
  // The consumers a user started at once.
  var forced: Set[str]

  def pending(cache: str): bool = warmings.get(cache) != Idle
  def patient(name: str): bool = {
    val until = consumers.get(name).until
    until < 0 or now < until
  }
  // The warmings a waiting consumer awaits.
  def awaits(name: str): Set[str] =
    if (consumers.get(name).state == Queued and patient(name))
      consumers.get(name).needs.filter(cache => pending(cache))
    else Set()
  def warmingAwaits(cache: str): Set[str] =
    neededBy(cache).filter(needed => pending(needed))
  // With what it awaits itself, which inherits its place.
  def promotedBy(name: str): Set[str] =
    awaits(name).union(awaits(name).map(cache => warmingAwaits(cache)).flatten())
  val promoted: Set[str] = CONSUMERS.map(name => promotedBy(name)).flatten()

  val busy = or {
    CACHES.exists(cache => warmings.get(cache) == WarmingRuns),
    CONSUMERS.exists(name => consumers.get(name).state == Started and not(name.in(forced))),
  }

  // Admission takes the first eligible work in rank order: each consumer
  // behind the warmings it promotes, and speculative warmings last.
  def startable(name: str): bool =
    consumers.get(name).state == Queued and awaits(name) == Set()
  def warmable(cache: str): bool =
    warmings.get(cache) == WarmingQueued and warmingAwaits(cache) == Set()
  def ready(name: str): bool =
    startable(name) or promotedBy(name).exists(cache => warmable(cache))
  val first: str = RANKED.foldl("", (chosen, name) =>
    if (chosen == "" and ready(name)) name else chosen)

  action init = {
    nondet limit = Set(-1, PATIENCE).oneOf()
    nondet needs = CACHES.powerset().oneOf()
    nondet queued = CACHES.powerset().oneOf()
    all {
      now' = 0,
      warmings' = CACHES.mapBy(cache => if (cache.in(queued)) WarmingQueued else Idle),
      consumers' = Map(
        "agent" -> { needs: Set("site"), until: -1, state: Queued },
        "command" -> { needs: needs, until: limit, state: Queued },
      ),
      forced' = Set(),
    }
  }

  action setRun(name: str, state: Run): bool =
    consumers' = consumers.setBy(name, consumer => { ...consumer, state: state })

  action admitConsumer(name: str): bool = all {
    not(busy), first == name, startable(name),
    setRun(name, Started),
    now' = now, warmings' = warmings, forced' = forced,
  }

  action admitWarming(cache: str): bool = all {
    not(busy), warmable(cache),
    if (first == "") true else and { not(startable(first)), cache.in(promotedBy(first)) },
    warmings' = warmings.set(cache, WarmingRuns),
    now' = now, consumers' = consumers, forced' = forced,
  }

  // Its outputs are useful or it failed. Either way nothing is pending, so
  // its consumers go on, with outputs or cold.
  action endWarming(cache: str): bool = all {
    warmings.get(cache) == WarmingRuns,
    warmings' = warmings.set(cache, Idle),
    now' = now, consumers' = consumers, forced' = forced,
  }

  // The default branch moved, or protection stopped the warming.
  action queueWarming(cache: str): bool = all {
    warmings.get(cache) == Idle, now < END,
    warmings' = warmings.set(cache, WarmingQueued),
    now' = now, consumers' = consumers, forced' = forced,
  }

  action endConsumer(name: str): bool = all {
    consumers.get(name).state == Started,
    setRun(name, Gone),
    now' = now, warmings' = warmings, forced' = forced,
  }

  action cancel(name: str): bool = all {
    consumers.get(name).state == Queued,
    setRun(name, Gone),
    now' = now, warmings' = warmings, forced' = forced,
  }

  // `shoal queue start` on a command starts it past the limits.
  action startAtOnce = all {
    consumers.get("command").state == Queued,
    setRun("command", Started),
    forced' = forced.union(Set("command")),
    now' = now, warmings' = warmings,
  }

  // One-shot runs end with the daemon, whose next refresh queues what is
  // still unwarmed. A launch's entry survives with its needs.
  action restart = all {
    now < END,
    warmings' = CACHES.mapBy(cache => if (pending(cache)) WarmingQueued else Idle),
    setRun("command", Gone),
    now' = now, forced' = forced,
  }

  action tick = all {
    now < END,
    now' = now + 1,
    warmings' = warmings, consumers' = consumers, forced' = forced,
  }

  action step = {
    nondet name = CONSUMERS.oneOf()
    nondet cache = CACHES.oneOf()
    any {
      admitConsumer(name), endConsumer(name), cancel(name),
      admitWarming(cache), endWarming(cache), queueWarming(cache),
      startAtOnce, restart, tick,
    }
  }

  // Only a waiting consumer whose patience lasts promotes a warming.
  val promotionHasDemand = promoted.forall(cache =>
    CONSUMERS.exists(name => and {
      consumers.get(name).state == Queued,
      patient(name),
      or {
        cache.in(consumers.get(name).needs),
        consumers.get(name).needs.exists(needed => cache.in(neededBy(needed))),
      },
    }))

  // Work that waits holds no room, so whatever it waits for can start.
  val neverStuck = or {
    CONSUMERS.forall(name => consumers.get(name).state != Queued),
    busy,
    first != "",
  }

  // A patience that ended holds nothing back.
  val expiryReleases = CONSUMERS.forall(name =>
    (consumers.get(name).state == Queued and not(patient(name))) implies startable(name))

  val invariants = promotionHasDemand and neverStuck and expiryReleases

  action start(needs: Set[str], until: int): bool = all {
    now' = 0,
    warmings' = CACHES.mapBy(_ => WarmingQueued),
    consumers' = Map(
      "agent" -> { needs: Set("site"), until: -1, state: Queued },
      "command" -> { needs: needs, until: until, state: Queued },
    ),
    forced' = Set(),
  }

  // The agent waits for `site`, which waits for `base`, which goes first.
  run nestedWarmingsRunInOrderTest =
    start(Set(), -1)
      .then(all { assert(not(warmable("site"))), admitWarming("base") })
      .then(endWarming("base"))
      .then(admitWarming("site"))
      .then(all { assert(not(startable("agent"))), endWarming("site") })
      .then(admitConsumer("agent"))

  // The command goes on at its deadline while the agent waits on.
  run expiryReleasesOneConsumerTest =
    start(Set("base"), PATIENCE)
      .then(admitWarming("base"))
      .then(tick)
      .then(all { assert(not(startable("command"))), tick })
      .expect(startable("command") and not(startable("agent")))

  // Without a waiting consumer, warming is speculative again.
  run cancellationWithdrawsItsDemandTest =
    start(Set("base"), PATIENCE)
      .then(cancel("agent"))
      .expect(promoted == Set("base"))
      .then(cancel("command"))
      .expect(promoted == Set())
      .then(admitWarming("base"))

  run restartKeepsTheAgentsDemandTest =
    start(Set("base"), PATIENCE)
      .then(admitWarming("base"))
      .then(restart)
      .expect(promoted == CACHES and warmable("base"))
}
