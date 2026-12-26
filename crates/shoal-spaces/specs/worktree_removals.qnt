module worktreeRemovals {
  pure val SPACES = Set(1, 2, 3)

  pure def parentOf(s: int): int = if (s == 2) 1 else 0

  pure def childrenOf(s: int): Set[int] = SPACES.filter(c => parentOf(c) == s)

  // Models `taken_with`.
  pure def subtree(s: int): Set[int] = Set(s).union(childrenOf(s))

  // Models `remove_reserved`.
  type Life = Alive | Taken(int) | Removing(int) | Removed

  type Access = NoAccess | Read | Write

  // Models `reserve_lifecycle_for_removal`.
  type Tree = Present | Reserved(int) | RemovingForAll | Gone

  // Models `accesses::fate`.
  type Fate = Untouched | Stays | Goes(int)

  type Kept = { tree: bool, worker: bool, access: Access, hold: bool, names: bool }

  pure val NOTHING_KEPT: Kept = {
    tree: false, worker: false, access: NoAccess, hold: false, names: false,
  }

  // Models `worktree_removals`.
  type TreeKept = { tree: bool, worker: int, access: int -> Access, hold: int -> bool }

  pure val NO_TREE_KEPT: TreeKept = {
    tree: false,
    worker: 0,
    access: SPACES.mapBy(_ => NoAccess),
    hold: SPACES.mapBy(_ => false),
  }

  type State = {
    life: int -> Life,
    tree: Tree,
    worker: int,
    access: int -> Access,
    hold: int -> bool,
    kept: int -> Kept,
    treeKept: TreeKept,
    // Models `replicas::WorktreeCopy`: a replica of a worktree whose home is
    // another machine, which no space works in.
    replica: bool,
  }

  var w: State

  pure def gone(l: Life): bool = l == Removed

  pure def rootOf(l: Life): int = match l {
    | Taken(r) => r
    | Removing(r) => r
    | _ => 0
  }

  def takenBy(root: int): Set[int] = SPACES.filter(s => rootOf(w.life.get(s)) == root)

  // Models `replicas::WorktreeCopy::kept_by`.
  pure def keeps(st: State, s: int): bool =
    st.hold.get(s) or (st.replica and st.access.get(s) != NoAccess)

  // Models `accesses::fate`.
  pure def fate(st: State, taken: Set[int]): Fate = {
    val accessors = SPACES.filter(s => st.access.get(s) != NoAccess)
    val touched = taken.exists(s => accessors.contains(s) or s == st.worker)
    val holdersLeft = SPACES.exists(s => keeps(st, s) and not(taken.contains(s))
      and not(gone(st.life.get(s))))
    val workerLeft = st.worker != 0 and not(taken.contains(st.worker))
    if (not(touched) or st.tree == Gone) Untouched
    else if (workerLeft or holdersLeft) Stays
    else if (taken.contains(st.worker)) Goes(st.worker)
    else Goes(nearestRoot(taken.filter(s => keeps(st, s))))
  }

  pure def nearestRoot(spaces: Set[int]): int =
    if (spaces.contains(1)) 1 else if (spaces.contains(3)) 3 else 2

  action init = {
    nondet replica = Set(true, false).oneOf()
    nondet worker = (if (replica) Set(0) else SPACES).oneOf()
    nondet holds = SPACES.powerset().oneOf()
    nondet reads = SPACES.powerset().oneOf()
    all {
      not(replica) or holds.union(reads).size() > 0,
      w' = {
        life: SPACES.mapBy(_ => Alive),
        tree: Present,
        worker: worker,
        access: SPACES.mapBy(s =>
          if (s == worker or holds.contains(s)) Write
          else if (reads.contains(s)) Read
          else NoAccess),
        hold: SPACES.mapBy(s => s == worker or holds.contains(s)),
        kept: SPACES.mapBy(_ => NOTHING_KEPT),
        treeKept: NO_TREE_KEPT,
        replica: replica,
      },
    }
  }

  def keeper(s: int): bool = not(gone(w.life.get(s)))

  // Models `accesses::changes::kept_by_others`.
  def keptByOthers(s: int): bool =
    (w.worker != 0 and w.worker != s and keeper(w.worker))
      or SPACES.exists(o => o != s and keeps(w, o) and keeper(o))

  // Models `accesses::records::grant`.
  action grants(s: int, a: Access, h: bool): bool = all {
    w.life.get(s) == Alive,
    w.tree == Present,
    w.access.get(s) == NoAccess,
    a != NoAccess,
    w' = { ...w, access: w.access.set(s, a), hold: w.hold.set(s, h) },
  }

  // Models `accesses::changes::changed_access`.
  action changes(s: int, a: Access, h: bool): bool = all {
    w.life.get(s) == Alive,
    w.tree == Present,
    w.access.get(s) != NoAccess,
    a != NoAccess,
    w.worker != s or (h and (a == Write or w.access.get(s) != Write)),
    w.worker == s or h or not(w.hold.get(s)) or w.replica or keptByOthers(s),
    w' = { ...w, access: w.access.set(s, a), hold: w.hold.set(s, h) },
  }

  // Models `accesses::changes::released`. The last keeper's release removes
  // the worktree for every space instead, as `removesForAll` does.
  action releases(s: int): bool = all {
    w.life.get(s) == Alive,
    w.tree == Present,
    w.access.get(s) != NoAccess,
    w.worker != s,
    keptByOthers(s),
    w' = { ...w, access: w.access.set(s, NoAccess), hold: w.hold.set(s, false) },
  }

  // Models `record::moved_directory` for a release by the space working in
  // the worktree. It ends the access when another space keeps the worktree,
  // and otherwise leaves the hold for the release that removes it for every
  // space, as `removesForAll` does, once the move ends.
  action movesOut(s: int): bool = all {
    w.life.get(s) == Alive,
    w.tree == Present,
    w.worker == s,
    val ends = keptByOthers(s)
    w' = { ...w,
      worker: 0,
      access: if (ends) w.access.set(s, NoAccess) else w.access,
      hold: if (ends) w.hold.set(s, false) else w.hold,
    },
  }

  // Models `return_worker` and `record::moved_directory`: a restored
  // worktree's former worker, whose access and hold came back, moves in.
  action movesBackIn(s: int): bool = all {
    w.life.get(s) == Alive,
    w.tree == Present,
    w.worker == 0,
    w.access.get(s) == Write,
    w.hold.get(s),
    w' = { ...w, worker: s },
  }

  // Models `space_removals::reserve`.
  action begins(root: int): bool = all {
    w.life.get(root) == Alive,
    subtree(root).forall(s => w.life.get(s) == Alive or gone(w.life.get(s))),
    w' = { ...w, life: w.life.keys().mapBy(s =>
      if (subtree(root).contains(s) and w.life.get(s) == Alive) Taken(root)
      else w.life.get(s)) },
  }

  // Models `reserve_space_guarded`.
  action stepBegins(s: int): bool = {
    val root = rootOf(w.life.get(s))
    all {
      w.life.get(s) == Taken(root),
      childrenOf(s).forall(c => not(takenBy(root).contains(c))),
      val takes = fate(w, takenBy(root)) == Goes(s)
      all {
        not(takes) or w.tree == Present,
        w' = { ...w,
          life: w.life.set(s, Removing(root)),
          tree: if (takes) Reserved(root) else w.tree,
        },
      },
    }
  }

  // Models `delete_record`, `keep_held_worktrees`.
  action stepEnds(s: int): bool = {
    val root = rootOf(w.life.get(s))
    val now = fate(w, takenBy(root))
    all {
      w.life.get(s) == Removing(root),
      now != Goes(s) or w.tree == Reserved(root),
      val takes = now == Goes(s)
      // A replica's removal keeps no record that would bring it back
      // without its home.
      val dropsReplica = takes and w.replica
      val held = takes and w.worker != s and not(w.replica)
      val record = {
        tree: takes and not(held) and not(dropsReplica),
        worker: w.worker == s,
        access: if (held or dropsReplica) NoAccess else w.access.get(s),
        hold: not(held) and not(dropsReplica) and w.hold.get(s),
        names: held,
      }
      w' = { ...w,
        life: w.life.set(s, Removed),
        tree: if (takes) Gone else w.tree,
        worker: if (w.worker == s) 0 else w.worker,
        access: if (takes) w.access.keys().mapBy(_ => NoAccess) else w.access.set(s, NoAccess),
        hold: if (takes) w.hold.keys().mapBy(_ => false) else w.hold.set(s, false),
        kept: w.kept.set(s, if (takes or record.worker) record else NOTHING_KEPT),
        treeKept: if (held) { tree: true, worker: 0, access: w.access, hold: w.hold }
          else w.treeKept,
      },
    }
  }

  // Models `release_space`.
  action fails(root: int): bool = all {
    takenBy(root).size() > 0,
    w' = { ...w,
      life: w.life.keys().mapBy(s => if (rootOf(w.life.get(s)) == root) Alive else w.life.get(s)),
      tree: if (w.tree == Reserved(root)) Present else w.tree,
    },
  }

  // Models `fail_interrupted_removals`.
  action restarts = all {
    w' = { ...w,
      life: w.life.keys().mapBy(s => if (gone(w.life.get(s))) Removed else Alive),
      tree: match w.tree { | Reserved(_) => Present | RemovingForAll => Present | _ => w.tree },
      treeKept: if (w.tree == RemovingForAll) NO_TREE_KEPT else w.treeKept,
    },
  }

  // Models `remove_unworked_worktree`.
  action removesForAll = all {
    w.tree == Present,
    w.worker == 0 or w.life.get(w.worker) == Alive,
    w' = { ...w, tree: RemovingForAll },
  }

  // Models `worktree_removals::records::keep`.
  action keepsForAll = all {
    w.tree == RemovingForAll,
    not(w.replica),
    not(w.treeKept.tree),
    w' = { ...w,
      treeKept: { tree: true, worker: w.worker, access: w.access, hold: w.hold },
    },
  }

  // Models `spaces::records::remove_worktree`.
  action removedForAll = all {
    w.tree == RemovingForAll,
    w.treeKept.tree or w.replica,
    w' = { ...w,
      tree: Gone,
      worker: 0,
      access: w.access.keys().mapBy(_ => NoAccess),
      hold: w.hold.keys().mapBy(_ => false),
    },
  }

  // Models `forget_record_of_kept_worktree`.
  action removalForAllFails = all {
    w.tree == RemovingForAll,
    w' = { ...w, tree: Present, treeKept: NO_TREE_KEPT },
  }

  // Models `worktree_removals::restore::plan`.
  action restoresTree(opener: int, agentless: bool): bool = {
    val k = w.treeKept
    val here = SPACES.filter(s => w.life.get(s) == Alive)
    val worker = if (agentless and here.contains(k.worker)) k.worker else 0
    all {
      k.tree,
      w.tree == Gone,
      worker != 0 or (here.contains(opener) and k.hold.get(opener)),
      w' = { ...w,
        tree: Present,
        worker: worker,
        access: w.access.keys().mapBy(s => if (here.contains(s)) k.access.get(s) else NoAccess),
        hold: w.hold.keys().mapBy(s => here.contains(s) and k.hold.get(s)),
        treeKept: NO_TREE_KEPT,
      },
    }
  }

  // Models `restore`, `reopen_held_worktrees`.
  action restores(s: int): bool = {
    val k = w.kept.get(s)
    val t = w.treeKept
    val reopens = k.names and t.tree and w.tree == Gone
    val here = SPACES.filter(x => x == s or w.life.get(x) == Alive)
    all {
      gone(w.life.get(s)),
      parentOf(s) == 0 or w.life.get(parentOf(s)) == Alive,
      not(k.tree) or w.tree == Gone,
      k.tree or not(k.worker) or (w.tree == Present and w.worker == 0),
      w' = if (reopens) { ...w,
        life: w.life.set(s, Alive),
        tree: Present,
        access: w.access.keys().mapBy(x => if (here.contains(x)) t.access.get(x) else NoAccess),
        hold: w.hold.keys().mapBy(x => here.contains(x) and t.hold.get(x)),
        kept: w.kept.set(s, NOTHING_KEPT),
        treeKept: NO_TREE_KEPT,
      } else { ...w,
        life: w.life.set(s, Alive),
        tree: if (k.tree) Present else w.tree,
        worker: if (k.worker) s else w.worker,
        access: w.access.set(s, k.access),
        hold: w.hold.set(s, k.hold),
        kept: w.kept.set(s, NOTHING_KEPT),
      },
    }
  }

  action step = any {
    nondet s = SPACES.oneOf()
    any {
      nondet a = Set(Read, Write).oneOf()
      nondet h = Set(true, false).oneOf()
      any { grants(s, a, h), changes(s, a, h) },
      releases(s),
      movesOut(s),
      movesBackIn(s),
      begins(s),
      stepBegins(s),
      stepEnds(s),
      fails(s),
      restores(s),
    },
    restarts,
    removesForAll,
    keepsForAll,
    removedForAll,
    removalForAllFails,
    nondet opener = SPACES.oneOf()
    nondet agentless = Set(true, false).oneOf()
    restoresTree(opener, agentless),
  }

  val neverLeftBehind = w.tree != Gone implies
    ((w.worker != 0 and keeper(w.worker)) or SPACES.exists(s => keeps(w, s) and keeper(s)))

  val noAccessToAGoneWorktree = w.tree == Gone implies SPACES.forall(s => w.access.get(s) == NoAccess)

  val goneIsKeptOnce = w.tree == Gone implies
    SPACES.filter(s => w.kept.get(s).tree and gone(w.life.get(s))).size()
      + (if (w.treeKept.tree) 1 else 0) == (if (w.replica) 0 else 1)

  val aReplicaStaysWhileASpaceHasAccess = w.replica and w.tree != Gone implies
    SPACES.exists(s => w.access.get(s) != NoAccess and keeper(s))

  val holdersKeepIt = SPACES.forall(s => w.hold.get(s) and w.life.get(s) == Alive implies w.tree != Gone)

  val treeKeptOnlyWhileGone = w.treeKept.tree implies
    (w.tree == Gone or w.tree == RemovingForAll)

  val workerWritesAndHolds = w.worker != 0 implies
    (w.access.get(w.worker) == Write and w.hold.get(w.worker))

  val invariants = and {
    neverLeftBehind,
    noAccessToAGoneWorktree,
    goneIsKeptOnce,
    holdersKeepIt,
    workerWritesAndHolds,
    treeKeptOnlyWhileGone,
    aReplicaStaysWhileASpaceHasAccess,
  }

  action start(worker: int, holders: Set[int]): bool = all {
    w' = {
      life: SPACES.mapBy(_ => Alive),
      tree: Present,
      worker: worker,
      access: SPACES.mapBy(s => if (s == worker or holders.contains(s)) Write else NoAccess),
      hold: SPACES.mapBy(s => s == worker or holders.contains(s)),
      kept: SPACES.mapBy(_ => NOTHING_KEPT),
      treeKept: NO_TREE_KEPT,
      replica: false,
    },
  }

  action startReplica(readers: Set[int]): bool = all {
    w' = {
      life: SPACES.mapBy(_ => Alive),
      tree: Present,
      worker: 0,
      access: SPACES.mapBy(s => if (readers.contains(s)) Read else NoAccess),
      hold: SPACES.mapBy(_ => false),
      kept: SPACES.mapBy(_ => NOTHING_KEPT),
      treeKept: NO_TREE_KEPT,
      replica: true,
    },
  }

  run aReplicaStaysWithAReaderTheRemovalLeavesTest =
    startReplica(Set(2, 3))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .expect(w.tree == Present and w.access.get(2) == Read)

  run aReplicaGoesWithItsLastReaderAndKeepsNoRecordTest =
    startReplica(Set(3))
      .then(begins(3))
      .then(stepBegins(3))
      .expect(w.tree == Reserved(3))
      .then(stepEnds(3))
      .expect(w.tree == Gone and not(w.kept.get(3).tree) and not(w.kept.get(3).names)
        and not(w.treeKept.tree))
      .then(restores(3))
      .expect(w.tree == Gone and w.access.get(3) == NoAccess)

  run theLastReaderOfAReplicaReleasesOnlyThroughARemovalForEverySpaceTest =
    startReplica(Set(3))
      .then(releases(3))
      .fail()

  run aReplicaRemovedForEverySpaceKeepsNoRecordTest =
    startReplica(Set(3))
      .then(removesForAll)
      .then(removedForAll)
      .expect(w.tree == Gone and not(w.treeKept.tree))

  run aHeldWorktreeStaysWhenItsWorkerGoesTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .expect(w.tree == Present and w.worker == 0 and w.hold.get(1)
        and w.kept.get(3).worker and not(w.kept.get(3).tree))

  run workerThenHolderRemoved =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(begins(1))
      .then(stepBegins(2))
      .then(stepEnds(2))

  run theLastHolderTakesAWorktreeWithoutAWorkerTest =
    workerThenHolderRemoved
      .then(stepBegins(1))
      .expect(w.tree == Reserved(1))
      .then(stepEnds(1))
      .expect(w.tree == Gone and w.treeKept.tree and w.kept.get(1).names
        and not(w.kept.get(1).tree))
      .then(restores(1))
      .expect(w.tree == Present and w.hold.get(1) and w.access.get(1) == Write)

  run aWorkerWaitsForTheWorktreeItsHolderTookTest =
    workerThenHolderRemoved.then(stepBegins(1)).then(stepEnds(1)).then(restores(3)).fail()

  run aWorkerComesBackToTheWorktreeItsHolderBroughtBackTest =
    workerThenHolderRemoved
      .then(stepBegins(1))
      .then(stepEnds(1))
      .then(restores(1))
      .then(restores(3))
      .expect(w.worker == 3 and w.hold.get(1) and w.hold.get(3))

  run aRestoredWorkerWorksThereAgainTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(restores(3))
      .expect(w.worker == 3 and w.hold.get(1) and w.hold.get(3) and w.tree == Present)

  run concurrentRemovalsOfWorkerAndHolder =
    start(3, Set(1))
      .then(begins(3))
      .then(begins(1))
      .then(stepBegins(3))
      .then(stepBegins(2))
      .then(stepEnds(2))
      .then(stepBegins(1))
      .expect(w.tree == Present)
      .then(stepEnds(3))

  run theLastOfConcurrentRemovalsRefusesTest =
    concurrentRemovalsOfWorkerAndHolder.then(stepEnds(1)).fail()

  run aRestoredWorkerIsRemovedAgainWithItsWorktreeTest =
    start(3, Set())
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .expect(w.tree == Gone)
      .then(restores(3))
      .expect(w.worker == 3 and w.tree == Present)
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .expect(w.tree == Gone and w.kept.get(3).tree)

  run aRetryAfterConcurrentRemovalsTakesTheWorktreeTest =
    concurrentRemovalsOfWorkerAndHolder
      .then(fails(1))
      .then(begins(1))
      .then(stepBegins(1))
      .then(stepEnds(1))
      .expect(w.tree == Gone and w.treeKept.tree and w.kept.get(1).names)

  run aWorktreeRemovedForEverySpaceComesBackTest =
    start(3, Set(1))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removedForAll)
      .expect(w.tree == Gone and w.worker == 0 and not(w.hold.get(1))
        and w.treeKept.worker == 3 and w.treeKept.hold.get(1))
      .then(restoresTree(1, true))
      .expect(w.tree == Present and w.worker == 3 and w.hold.get(1) and w.hold.get(3))

  run aFailedRemovalForEverySpaceForgetsItsRecordTest =
    start(3, Set(1))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removalForAllFails)
      .expect(w.tree == Present and not(w.treeKept.tree))
      .then(restoresTree(1, true))
      .fail()

  run aWorkerWithASavedAgentMovesBackIntoItsRestoredWorktreeTest =
    start(3, Set(1))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removedForAll)
      .then(restoresTree(1, false))
      .expect(w.tree == Present and w.worker == 0 and w.hold.get(3)
        and w.access.get(3) == Write and w.hold.get(1))
      .then(movesBackIn(3))
      .expect(w.worker == 3)

  run aRestoreWithOnlyAReaderLeftIsRefusedTest =
    start(3, Set())
      .then(grants(2, Read, false))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removedForAll)
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(restoresTree(2, true))
      .fail()

  run aHolderCannotTakeAWorktreeRemovedForEverySpaceTest =
    workerThenHolderRemoved
      .then(removesForAll)
      .then(stepBegins(1))
      .fail()

  run aReleaseLeavesTheWorktreeToItsOtherHolderTest =
    start(3, Set(1, 2))
      .then(releases(2))
      .expect(w.tree == Present and w.access.get(2) == NoAccess and w.hold.get(1))

  run theLastHolderCannotDropItsHoldTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(changes(1, Read, false))
      .fail()

  run theLastHolderReleasesOnlyThroughARemovalForEverySpaceTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(releases(1))
      .fail()

  run aReaderMayHoldTest =
    start(3, Set())
      .then(grants(2, Read, true))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .expect(w.tree == Present and w.hold.get(2) and w.access.get(2) == Read)

  run aWorkerWaitsForAWorktreeRemovedForEverySpaceTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(removesForAll)
      .then(restores(3))
      .fail()

  run aWorkerMovesOutAndLeavesTheWorktreeToItsHolderTest =
    start(3, Set(1))
      .then(movesOut(3))
      .expect(w.worker == 0 and w.access.get(3) == NoAccess and w.hold.get(1)
        and w.tree == Present)

  run theLastKeeperMovesOutBeforeItsReleaseRemovesTheWorktreeTest =
    start(3, Set())
      .then(movesOut(3))
      .expect(w.worker == 0 and w.hold.get(3))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removedForAll)
      .expect(w.tree == Gone and w.access.get(3) == NoAccess)
}
