// The numbers the hub gives the repositories its machines register, as
// docs/design/hub.md (Repository numbers) describes them: each machine's
// own numbers, the hub's numbers and rows, and each report's answer, which
// may be lost. The hub's decision models `replace` in
// `crates/shoal-hub/src/directory/repositories.rs` with its `numbering.rs`,
// and a machine taking an answer models `take_numbers` in
// `crates/shoal-repositories/src/numbers.rs`. A machine leaving the hub and
// a repository gaining an origin are left out.
//
// A report and its answer are actions of their own, so the simulator tries
// a lost answer, a retry and another machine's report between them.
module repositories {
  pure val MACHINES = Set("m1", "m2")
  // Each repository a machine may register, with its origin, "" for none:
  // two checkouts of one origin on m1, that origin on m2, another origin
  // and a repository without one.
  pure val REPOS: str -> { machine: str, origin: str } = Map(
    "web1" -> { machine: "m1", origin: "web" },
    "copy1" -> { machine: "m1", origin: "web" },
    "notes1" -> { machine: "m1", origin: "" },
    "web2" -> { machine: "m2", origin: "web" },
    "app2" -> { machine: "m2", origin: "app" },
  )

  // What a number of the hub's stands for (`numbering::Key`): an origin on
  // every machine, or one repository.
  type Key = Origin(str) | Lone(str)

  type Held = { key: Key, number: int }

  // A repository as its machine reports it (`numbering::Checkout`); a
  // `given` of 0 when the hub gave it no number.
  type Checkout = { repo: str, origin: str, number: int, given: int }

  type State = {
    // The number each machine gives each repository it registers, 0 for one
    // it does not (`repositories`).
    numbers: str -> int,
    // The hub's numbers (`hub_repository_numbers`).
    held: Set[Held],
    // The number each repository's row holds, 0 without a row
    // (`hub_repositories`).
    rows: str -> int,
    // The key each row's number stands for, which the hub derives anew on
    // each report.
    rowKeys: str -> Key,
    // The answer on its way to each machine, while one is.
    answering: str -> bool,
    answer: str -> Set[(str, int)],
    // A report moved a number the hub gave, though its checkout came to
    // stand for no origin anew.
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

  // ---- A machine

  // It numbers a repository it registers on its own, the smallest number
  // free among its own.
  action register(r: str): bool = all {
    st.numbers.get(r) == 0,
    val own = reposOf(REPOS.get(r).machine).filter(o => st.numbers.get(o) > 0).map(o => st.numbers.get(o))
    st' = { ...st, numbers: st.numbers.set(r, smallestFree(own)) },
  }

  action remove(r: str): bool = all {
    st.numbers.get(r) > 0,
    st' = { ...st, numbers: st.numbers.set(r, 0) },
  }

  // `renumbering`: each repository the answer names takes its number, and
  // one it does not name whose number another takes moves to the smallest
  // number free.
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

  // ---- The hub (`replace`)

  // `numbering::keys`: one checkout of an origin on the machine stands for
  // it, the one the hub gave the origin's number, else the one reported
  // with it, else the first.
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

  // `numbering::still_held`: the keys whose numbers another machine's row
  // holds, or that the report or the hub's last answer gives back.
  pure def stillHeld(held: Set[Held], inRows: Set[int], pairs: List[(Key, int)]): Set[Key] =
    held.filter(h => inRows.contains(h.number) or pairs.foldl(false, (a, p) => a or p == (h.key, h.number)))
      .map(h => h.key)

  // `numbering::number`: a key still held keeps its number; a new one takes
  // its machine's number while that is free, else the smallest free.
  pure def numbered(held: Set[Held], still: Set[Key], reported: List[(Key, int)]): { held: Set[Held], numbers: List[int] } =
    reported.foldl({ held: held.filter(h => still.contains(h.key)), numbers: [] }, (acc, p) =>
      if (acc.held.exists(h => h.key == p._1)) { ...acc, numbers: acc.numbers.append(heldOf(acc.held, p._1)) }
      else
        val used = acc.held.map(h => h.number)
        val n = if (p._2 > 0 and not(used.contains(p._2))) p._2 else smallestFree(used)
        { held: acc.held.union(Set({ key: p._1, number: n })), numbers: acc.numbers.append(n) })

  // Whether a checkout of `checkouts` that `key` numbers comes to stand for
  // its origin: none of them stood for it, so the one that did went.
  pure def standsAnew(checkouts: List[Checkout], rowKeys: str -> Key, key: Key): bool = match key {
    | Origin(o) => not(checkouts.indices().exists(j =>
        checkouts[j].given > 0 and rowKeys.get(checkouts[j].repo) == Origin(o)))
    | Lone(_) => false
  }

  // A machine reports the repositories it registers in the order of its
  // numbers, and the hub replaces its rows and answers with their numbers.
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

  // ---- Invariants

  // A machine holds each of its numbers once.
  val eachNumberOnceOnAMachine = MACHINES.forall(m =>
    val registered = reposOf(m).filter(r => st.numbers.get(r) > 0)
    registered.map(r => st.numbers.get(r)).size() == registered.size())

  // The hub holds each number for one key, and each key under one number.
  val eachNumberOnceOnTheHub = and {
    st.held.map(h => h.number).size() == st.held.size(),
    st.held.map(h => h.key).size() == st.held.size(),
  }

  // Each row holds the number of the key it stands for, so one number
  // stands for an origin on every machine.
  val rowsHoldTheirKeysNumber = REPOS.keys().forall(r =>
    st.rows.get(r) > 0 implies heldOf(st.held, st.rowKeys.get(r)) == st.rows.get(r))

  // The hub gives a machine each number once.
  val eachRowNumberOnceOnAMachine = MACHINES.forall(m =>
    val rowed = reposOf(m).filter(r => st.rows.get(r) > 0)
    rowed.map(r => st.rows.get(r)).size() == rowed.size())

  // A number the hub gave changes only when its checkout comes to stand for
  // its origin, since the one that stood for it went, whatever answers were
  // lost and reports repeated.
  val numbersStay = not(st.moved)

  val invariants = and {
    eachNumberOnceOnAMachine,
    eachNumberOnceOnTheHub,
    rowsHoldTheirKeysNumber,
    eachRowNumberOnceOnAMachine,
    numbersStay,
  }

  // ---- Scenarios

  // m2 numbers app 1, so m1's checkouts of web take 2 and 3, and m1 takes
  // the hub's numbers.
  run aMachineTakesTheHubsNumbersTest =
    init
      .then(register("app2")).then(report("m2")).then(deliver("m2"))
      .then(register("web1")).then(register("copy1"))
      .then(report("m1")).then(deliver("m1"))
      .expect(st.numbers.get("web1") == 2 and st.numbers.get("copy1") == 3)

  // m1 loses the answer and reports its own numbers again, once m2 freed
  // the number its checkout of web had given itself.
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

  // The checkout standing for an origin goes, and m1's other checkout of it
  // takes the origin's number, which m2's row holds.
  run anotherCheckoutTakesTheOriginsNumberTest =
    init
      .then(register("web2")).then(report("m2")).then(deliver("m2"))
      .then(register("web1")).then(register("copy1"))
      .then(report("m1")).then(deliver("m1"))
      .then(remove("web1")).then(report("m1")).then(deliver("m1"))
      .expect(st.numbers.get("copy1") == 1 and st.rows.get("copy1") == 1)
}
