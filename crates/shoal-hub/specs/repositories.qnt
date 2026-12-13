// The hub's decision models `replace` in
// `crates/shoal-hub/src/directory/repositories.rs` with its `numbering.rs`,
// and a machine taking an answer models `take_numbers` in
// `crates/shoal-repositories/src/numbers.rs`.
module repositories {
  pure val MACHINES = Set("m1", "m2")
  pure val REPOS: str -> { machine: str, origin: str } = Map(
    "web1" -> { machine: "m1", origin: "web" },
    "copy1" -> { machine: "m1", origin: "web" },
    "notes1" -> { machine: "m1", origin: "" },
    "web2" -> { machine: "m2", origin: "web" },
    "app2" -> { machine: "m2", origin: "app" },
  )

  // Models `numbering::Key`.
  type Key = Origin(str) | Lone(str)

  type Held = { key: Key, number: int }

  // Models `numbering::Checkout`.
  type Checkout = { repo: str, origin: str, number: int, given: int }

  type State = {
    numbers: str -> int,
    // Models `hub_repository_numbers`.
    held: Set[Held],
    // Models `hub_repositories`.
    rows: str -> int,
    rowKeys: str -> Key,
    answering: str -> bool,
    answer: str -> Set[(str, int)],
    moved: bool,
  }

  var st: State

  action init = all {
    st' = {
      numbers: REPOS.keys().mapBy(_ => 0),
      held: Set(),
      rows: REPOS.keys().mapBy(_ => 0),
      rowKeys: REPOS.keys().mapBy(r => Lone(r)),
      answering: MACHINES.mapBy(_ => false),
      answer: MACHINES.mapBy(_ => Set()),
      moved: false,
    },
  }

  def reposOf(m: str): Set[str] = REPOS.keys().filter(r => REPOS.get(r).machine == m)

  pure def smallestFree(used: Set[int]): int =
    1.to(used.size() + 1).filter(n => not(used.contains(n))).fold(used.size() + 1, (a, n) => if (n < a) n else a)

  pure def heldOf(held: Set[Held], key: Key): int =
    held.fold(0, (a, h) => if (h.key == key) h.number else a)


  action register(r: str): bool = all {
    st.numbers.get(r) == 0,
    val own = reposOf(REPOS.get(r).machine).filter(o => st.numbers.get(o) > 0).map(o => st.numbers.get(o))
    st' = { ...st, numbers: st.numbers.set(r, smallestFree(own)) },
  }

  action remove(r: str): bool = all {
    st.numbers.get(r) > 0,
    st' = { ...st, numbers: st.numbers.set(r, 0) },
  }

  pure def taken(numbers: str -> int, repos: Set[str], given: Set[(str, int)]): str -> int =
    val named = given.filter(g => repos.contains(g._1) and numbers.get(g._1) > 0)
    val takenNumbers = named.map(g => g._2)
    val moving = repos.filter(r => numbers.get(r) > 0 and not(named.exists(g => g._1 == r)) and takenNumbers.contains(numbers.get(r)))
    val kept = repos.filter(r => numbers.get(r) > 0 and not(named.exists(g => g._1 == r)) and not(takenNumbers.contains(numbers.get(r))))
    val named_ = named.fold(numbers, (ns, g) => ns.set(g._1, g._2))
    val inUse = takenNumbers.union(kept.map(r => numbers.get(r)))
    moving.fold({ ns: named_, used: inUse }, (acc, r) =>
      val free = smallestFree(acc.used)
      { ns: acc.ns.set(r, free), used: acc.used.union(Set(free)) }
    ).ns

  action deliver(m: str): bool = all {
    st.answering.get(m),
    st' = { ...st,
      numbers: taken(st.numbers, reposOf(m), st.answer.get(m)),
      answering: st.answering.set(m, false),
    },
  }

  action lose(m: str): bool = all {
    st.answering.get(m),
    st' = { ...st, answering: st.answering.set(m, false) },
  }


  // Models `numbering::keys`.
  pure def holdsOrigin(held: Set[Held], c: Checkout, n: int): bool =
    c.origin != "" and n > 0 and heldOf(held, Origin(c.origin)) == n

  pure def keysOf(held: Set[Held], checkouts: List[Checkout]): List[Key] =
    val byGiven = checkouts.select(c => holdsOrigin(held, c, c.given))
    val byReported = checkouts.select(c => holdsOrigin(held, c, c.number))
    val ordered = byGiven.concat(byReported).concat(checkouts)
    val standing = ordered.foldl(Map(), (s, c) =>
      if (c.origin == "" or s.keys().contains(c.origin)) s else s.put(c.origin, c.repo))
    checkouts.foldl([], (ks, c) => ks.append(
      if (c.origin != "" and standing.get(c.origin) == c.repo) Origin(c.origin) else Lone(c.repo)))

  // Models `numbering::still_held`.
  pure def stillHeld(held: Set[Held], inRows: Set[int], pairs: List[(Key, int)]): Set[Key] =
    held.filter(h => inRows.contains(h.number) or pairs.foldl(false, (a, p) => a or p == (h.key, h.number)))
      .map(h => h.key)

  // Models `numbering::number`.
  pure def numbered(held: Set[Held], still: Set[Key], reported: List[(Key, int)]): { held: Set[Held], numbers: List[int] } =
    reported.foldl({ held: held.filter(h => still.contains(h.key)), numbers: [] }, (acc, p) =>
      if (acc.held.exists(h => h.key == p._1)) { ...acc, numbers: acc.numbers.append(heldOf(acc.held, p._1)) }
      else
        val used = acc.held.map(h => h.number)
        val n = if (p._2 > 0 and not(used.contains(p._2))) p._2 else smallestFree(used)
        { held: acc.held.union(Set({ key: p._1, number: n })), numbers: acc.numbers.append(n) })

  pure def standsAnew(checkouts: List[Checkout], rowKeys: str -> Key, key: Key): bool = match key {
    | Origin(o) => not(checkouts.indices().exists(j =>
        checkouts[j].given > 0 and rowKeys.get(checkouts[j].repo) == Origin(o)))
    | Lone(_) => false
  }

  action report(m: str): bool = all {
    val ordered = range(1, REPOS.keys().size() * 2 + 1).foldl([], (l, n) =>
      reposOf(m).filter(r => st.numbers.get(r) == n).fold(l, (l2, r) => l2.append(r)))
    val checkouts = ordered.foldl([], (l, r) => l.append({
      repo: r, origin: REPOS.get(r).origin, number: st.numbers.get(r), given: st.rows.get(r),
    }))
    val reportKeys = keysOf(st.held, checkouts)
    val order = range(0, checkouts.length())
    val places = checkouts.indices()
    val reported = order.foldl([], (l, i) => l.append((reportKeys[i], checkouts[i].number)))
    val given = order.foldl([], (l, i) => if (checkouts[i].given > 0) l.append((reportKeys[i], checkouts[i].given)) else l)
    val inRows = REPOS.keys().exclude(reposOf(m)).filter(r => st.rows.get(r) > 0).map(r => st.rows.get(r))
    val result = numbered(st.held, stillHeld(st.held, inRows, reported.concat(given)), reported)
    val rows = reposOf(m).fold(st.rows, (rs, r) => rs.set(r, 0))
    val rows_ = places.fold(rows, (rs, i) => rs.set(checkouts[i].repo, result.numbers[i]))
    val rowKeys = places.fold(st.rowKeys, (ks, i) => ks.set(checkouts[i].repo, reportKeys[i]))
    val moved = places.exists(i => and {
      checkouts[i].given > 0,
      result.numbers[i] != checkouts[i].given,
      not(standsAnew(checkouts, st.rowKeys, reportKeys[i])),
    })
    st' = { ...st,
      held: result.held,
      rows: rows_,
      rowKeys: rowKeys,
      answering: st.answering.set(m, true),
      answer: st.answer.set(m, places.map(i => (checkouts[i].repo, result.numbers[i]))),
      moved: st.moved or moved,
    },
  }

  action step = any {
    nondet r = REPOS.keys().oneOf()
    any { register(r), remove(r) },
    nondet m = MACHINES.oneOf()
    any { report(m), deliver(m), lose(m) },
  }


  val eachNumberOnceOnAMachine = MACHINES.forall(m =>
    val registered = reposOf(m).filter(r => st.numbers.get(r) > 0)
    registered.map(r => st.numbers.get(r)).size() == registered.size())

  val eachNumberOnceOnTheHub = and {
    st.held.map(h => h.number).size() == st.held.size(),
    st.held.map(h => h.key).size() == st.held.size(),
  }

  val rowsHoldTheirKeysNumber = REPOS.keys().forall(r =>
    st.rows.get(r) > 0 implies heldOf(st.held, st.rowKeys.get(r)) == st.rows.get(r))

  val eachRowNumberOnceOnAMachine = MACHINES.forall(m =>
    val rowed = reposOf(m).filter(r => st.rows.get(r) > 0)
    rowed.map(r => st.rows.get(r)).size() == rowed.size())

  val numbersStay = not(st.moved)

  val invariants = and {
    eachNumberOnceOnAMachine,
    eachNumberOnceOnTheHub,
    rowsHoldTheirKeysNumber,
    eachRowNumberOnceOnAMachine,
    numbersStay,
  }


  run aMachineTakesTheHubsNumbersTest =
    init
      .then(register("app2")).then(report("m2")).then(deliver("m2"))
      .then(register("web1")).then(register("copy1"))
      .then(report("m1")).then(deliver("m1"))
      .expect(st.numbers.get("web1") == 2 and st.numbers.get("copy1") == 3)

  run aRetryAfterALostAnswerKeepsTheHubsNumbersTest =
    init
      .then(register("app2")).then(report("m2")).then(deliver("m2"))
      .then(register("web1")).then(register("copy1"))
      .then(report("m1")).then(lose("m1"))
      .then(remove("app2")).then(report("m2")).then(deliver("m2"))
      .then(report("m1")).then(deliver("m1"))
      .expect(and {
        st.rows.get("web1") == 2,
        st.rows.get("copy1") == 3,
        st.numbers.get("web1") == 2,
        st.numbers.get("copy1") == 3,
      })

  run anotherCheckoutTakesTheOriginsNumberTest =
    init
      .then(register("web2")).then(report("m2")).then(deliver("m2"))
      .then(register("web1")).then(register("copy1"))
      .then(report("m1")).then(deliver("m1"))
      .then(remove("web1")).then(report("m1")).then(deliver("m1"))
      .expect(st.numbers.get("copy1") == 1 and st.rows.get("copy1") == 1)
}
