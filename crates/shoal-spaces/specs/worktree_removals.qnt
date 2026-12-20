// What the removals of the spaces with access to a worktree do to it on one
// machine, as docs/design/spaces.md#removing-a-worktree-with-a-space
// describes it: a removal keeps a worktree that a space it leaves holds, and
// takes one with the removal record of its worker, or else keeps it in a
// record of its own that the removal record of the last holder it takes
// names. `shoal worktree rm` removes it for every space, as
// docs/design/spaces.md#removing-a-worktree describes, keeping such a record
// too. Grants of access, the end of read access, restores and daemon
// restarts arrive between a removal's steps. Each action names the code whose decision it
// models.
module worktreeRemovals {
  // Space 1 is the parent of space 2; space 3 stands at the top.
  pure val SPACES = Set(1, 2, 3)

  pure def parentOf(s: int): int = if (s == 2) 1 else 0

  pure def childrenOf(s: int): Set[int] = SPACES.filter(c => parentOf(c) == s)

  // The space a removal begins at and the spaces below it, which it takes
  // (`taken_with`).
  pure def subtree(s: int): Set[int] = Set(s).union(childrenOf(s))

  // Where a space stands: here, taken by the removal that began at `root`
  // and not yet at its own step, at its step (`remove_reserved`), or kept
  // as a removal record.
  type Life = Alive | Taken(int) | Removing(int) | Removed

  type Access = NoAccess | Read | Write

  // The worktree: here, held for its removal by the removal that began at
  // `root` (`reserve_lifecycle_for_removal`) or by `shoal worktree rm`, or
  // gone.
  type Tree = Present | Reserved(int) | RemovingForAll | Gone

  // What a removal does to the worktree (`accesses::fate`): nothing, keep
  // it, or take it with the removal record of the space it names.
  type Fate = Untouched | Stays | Goes(int)

  // What a removal record keeps of the space's ties to the worktree: the
  // worktree's checkpoint, whether the space worked there, its access, and
  // whether it names the worktree's own record, which keeps a worktree the
  // space held last.
  type Kept = { tree: bool, worker: bool, access: Access, hold: bool, names: bool }

  pure val NOTHING_KEPT: Kept = {
    tree: false, worker: false, access: NoAccess, hold: false, names: false,
  }

  // What the worktree's own removal record keeps (`worktree_removals`):
  // whether it keeps the worktree, its worker, and each access and hold.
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
    // The space whose agent works in the worktree; 0 for none.
    worker: int,
    access: int -> Access,
    hold: int -> bool,
    kept: int -> Kept,
    treeKept: TreeKept,
  }

  var w: State

  pure def gone(l: Life): bool = l == Removed

  pure def rootOf(l: Life): int = match l {
    | Taken(r) => r
    | Removing(r) => r
    | _ => 0
  }

  // The spaces the removal that began at `root` still takes.
  def takenBy(root: int): Set[int] = SPACES.filter(s => rootOf(w.life.get(s)) == root)

  // The removal's decision for the worktree, from the worker, the accesses
  // and the spaces it takes, nearest the root first (`accesses::fate`). A
  // space it leaves that works there or holds the worktree keeps it;
  // otherwise it goes with the worker's record when the removal takes the
  // worker, else with the record of the first holder it takes.
  pure def fate(st: State, taken: Set[int]): Fate = {
    val accessors = SPACES.filter(s => st.access.get(s) != NoAccess)
    val touched = taken.exists(s => accessors.contains(s) or s == st.worker)
    val holdersLeft = SPACES.exists(s => st.hold.get(s) and not(taken.contains(s))
      and not(gone(st.life.get(s))))
    val workerLeft = st.worker != 0 and not(taken.contains(st.worker))
    if (not(touched) or st.tree == Gone) Untouched
    else if (workerLeft or holdersLeft) Stays
    else if (taken.contains(st.worker)) Goes(st.worker)
    else Goes(nearestRoot(taken.filter(s => st.hold.get(s))))
  }

  // The first of `spaces` in the order a removal lists the spaces it
  // takes: a parent before its child.
  pure def nearestRoot(spaces: Set[int]): int =
    if (spaces.contains(1)) 1 else if (spaces.contains(3)) 3 else 2

  action init = {
    nondet worker = SPACES.oneOf()
    nondet holds = SPACES.powerset().oneOf()
    nondet reads = SPACES.powerset().oneOf()
    all {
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
      },
    }
  }

  // A start or `shoal read` gives `s` an access it lacks, refused while a
  // removal holds the worktree or takes `s` (`accesses::records::grant`).
  // No grant changes an access a space has, so none drops a hold.
  action grants(s: int, a: Access, h: bool): bool = all {
    w.life.get(s) == Alive,
    w.tree == Present,
    w.access.get(s) == NoAccess,
    a != NoAccess,
    not(h) or a == Write,
    w' = { ...w, access: w.access.set(s, a), hold: w.hold.set(s, h) },
  }

  // `shoal unread` ends a read access, which keeps nothing.
  action unreads(s: int): bool = all {
    w.life.get(s) == Alive,
    w.access.get(s) == Read,
    w' = { ...w, access: w.access.set(s, NoAccess) },
  }

  // A removal begins at `root`, reserving each space it takes
  // (`space_removals::reserve`); one already taken refuses it.
  action begins(root: int): bool = all {
    w.life.get(root) == Alive,
    subtree(root).forall(s => w.life.get(s) == Alive or gone(w.life.get(s))),
    w' = { ...w, life: w.life.keys().mapBy(s =>
      if (subtree(root).contains(s) and w.life.get(s) == Alive) Taken(root)
      else w.life.get(s)) },
  }

  // A space's own step begins once the spaces below it are gone. The
  // removal that takes the worktree with this space's record holds it for
  // its removal (`reserve_space_guarded`); a worktree another operation
  // holds refuses it, which `fails` then models.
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

  // The transaction that deletes the space's record decides again
  // (`delete_record`). A worktree the removal takes goes, with every access
  // to it; otherwise only the space's access ends. The worker's record keeps
  // its worktree; a worktree a holder takes goes into a record of its own
  // with every access and hold (`keep_held_worktrees`), which the holder's
  // record names. A worktree the decision now takes, which the step did not
  // reserve, refuses the step, as the removal of a holder or worker that
  // ended meanwhile would leave it behind.
  action stepEnds(s: int): bool = {
    val root = rootOf(w.life.get(s))
    val now = fate(w, takenBy(root))
    all {
      w.life.get(s) == Removing(root),
      now != Goes(s) or w.tree == Reserved(root),
      val takes = now == Goes(s)
      val held = takes and w.worker != s
      val record = {
        tree: takes and not(held),
        worker: w.worker == s,
        access: if (held) NoAccess else w.access.get(s),
        hold: not(held) and w.hold.get(s),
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

  // A check fails or a step refuses: the spaces the removal still takes
  // stay, and the worktree it held returns (`release_space`).
  action fails(root: int): bool = all {
    takenBy(root).size() > 0,
    w' = { ...w,
      life: w.life.keys().mapBy(s => if (rootOf(w.life.get(s)) == root) Alive else w.life.get(s)),
      tree: if (w.tree == Reserved(root)) Present else w.tree,
    },
  }

  // The daemon restarts: the reservations go, and the worktree a removal
  // held fails, which a later removal takes from (`fail_interrupted_removals`).
  // A worktree removed for every space whose directory is still there loses
  // the record that removal kept, as when it fails; one Git deleted partway
  // keeps it, which the model leaves out.
  action restarts = all {
    w' = { ...w,
      life: w.life.keys().mapBy(s => if (gone(w.life.get(s))) Removed else Alive),
      tree: match w.tree { | Reserved(_) => Present | RemovingForAll => Present | _ => w.tree },
      treeKept: if (w.tree == RemovingForAll) NO_TREE_KEPT else w.treeKept,
    },
  }

  // `shoal worktree rm` holds the worktree for its removal for every space
  // (`remove_unworked_worktree`, or the worker's conversion, whose space
  // stays). A worktree another removal holds refuses it.
  action removesForAll = all {
    w.tree == Present,
    w.worker == 0 or w.life.get(w.worker) == Alive,
    w' = { ...w, tree: RemovingForAll },
  }

  // Once a checkpoint keeps its files, and before Git deletes it, the
  // worktree's record keeps its accesses and its worker
  // (`worktree_removals::records::keep`).
  action keepsForAll = all {
    w.tree == RemovingForAll,
    not(w.treeKept.tree),
    w' = { ...w,
      treeKept: { tree: true, worker: w.worker, access: w.access, hold: w.hold },
    },
  }

  // The record transaction (`spaces::records::remove_worktree`): the
  // worktree goes with every access to it, and the worker stays without a
  // worktree.
  action removedForAll = all {
    w.tree == RemovingForAll,
    w.treeKept.tree,
    w' = { ...w,
      tree: Gone,
      worker: 0,
      access: w.access.keys().mapBy(_ => NoAccess),
      hold: w.hold.keys().mapBy(_ => false),
    },
  }

  // A check, hook, checkpoint or Git's deletion fails: the worktree
  // returns, and a record kept for it goes, since its directory is still
  // there (`forget_record_of_kept_worktree`). One Git deleted partway keeps
  // its record for the retry, which the model leaves out.
  action removalForAllFails = all {
    w.tree == RemovingForAll,
    w' = { ...w, tree: Present, treeKept: NO_TREE_KEPT },
  }

  // `shoal restore` of the worktree's record gives each space that is here
  // its access and hold back. The worker works there again when it is here
  // and its agent never ran (`agentless`); one with a saved agent only gets
  // its access back. Otherwise `opener`, a space here that held the
  // worktree, opens it. A restore with neither is refused, since nothing
  // would keep the worktree (`worktree_removals::restore::plan`).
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

  // A restore reopens `s` below a parent that is here. Its record's
  // worktree comes back with its access and hold; a space that worked in a
  // worktree that stayed takes its access back and works there again,
  // which a gone worktree or another worker refuses (`restore`). A worktree
  // the record names comes back from its own record, as `restoresTree`
  // opens it with `s` holding it (`reopen_held_worktrees`).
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
      grants(s, a, h),
      unreads(s),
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

  // ---- Invariants

  def keeper(s: int): bool = not(gone(w.life.get(s)))

  // A worktree that is here has a space that works there or holds it.
  val neverLeftBehind = w.tree != Gone implies
    ((w.worker != 0 and keeper(w.worker)) or SPACES.exists(s => w.hold.get(s) and keeper(s)))

  // Every access is to a worktree that is here.
  val noAccessToAGoneWorktree = w.tree == Gone implies SPACES.forall(s => w.access.get(s) == NoAccess)

  // A gone worktree is kept in exactly one removal record: a space's or
  // its own.
  val goneIsKeptOnce = w.tree == Gone implies
    SPACES.filter(s => w.kept.get(s).tree and gone(w.life.get(s))).size()
      + (if (w.treeKept.tree) 1 else 0) == 1

  // A holder that no removal takes loses the worktree only to its own
  // removal record.
  val holdersKeepIt = SPACES.forall(s => w.hold.get(s) and w.life.get(s) == Alive implies w.tree != Gone)

  // The worktree's own record keeps it only while it goes or is gone, so no
  // restore takes a worktree that is here.
  val treeKeptOnlyWhileGone = w.treeKept.tree implies
    (w.tree == Gone or w.tree == RemovingForAll)

  // The worker writes the worktree and holds it.
  val workerWritesAndHolds = w.worker != 0 implies
    (w.access.get(w.worker) == Write and w.hold.get(w.worker))

  val invariants = and {
    neverLeftBehind,
    noAccessToAGoneWorktree,
    goneIsKeptOnce,
    holdersKeepIt,
    workerWritesAndHolds,
    treeKeptOnlyWhileGone,
  }

  // ---- Scenarios

  action start(worker: int, holders: Set[int]): bool = all {
    w' = {
      life: SPACES.mapBy(_ => Alive),
      tree: Present,
      worker: worker,
      access: SPACES.mapBy(s => if (s == worker or holders.contains(s)) Write else NoAccess),
      hold: SPACES.mapBy(s => s == worker or holders.contains(s)),
      kept: SPACES.mapBy(_ => NOTHING_KEPT),
      treeKept: NO_TREE_KEPT,
    },
  }

  // The worker's removal keeps a worktree another space holds, ending only
  // the worker's access.
  run aHeldWorktreeStaysWhenItsWorkerGoesTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .expect(w.tree == Present and w.worker == 0 and w.hold.get(1)
        and w.kept.get(3).worker and not(w.kept.get(3).tree))

  // The worker's removal, then the removal of the worktree's last holder.
  run workerThenHolderRemoved =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(begins(1))
      .then(stepBegins(2))
      .then(stepEnds(2))

  // The last holder's removal takes the worktree whose worker went into a
  // record of its own, which the holder's record names, and the holder's
  // restore brings it back with the holder's access and hold.
  run theLastHolderTakesAWorktreeWithoutAWorkerTest =
    workerThenHolderRemoved
      .then(stepBegins(1))
      .expect(w.tree == Reserved(1))
      .then(stepEnds(1))
      .expect(w.tree == Gone and w.treeKept.tree and w.kept.get(1).names
        and not(w.kept.get(1).tree))
      .then(restores(1))
      .expect(w.tree == Present and w.hold.get(1) and w.access.get(1) == Write)

  // The worker that worked in a worktree its holder took cannot come back
  // while the worktree is gone, and comes back to work there once the
  // holder's restore brought it back.
  run aWorkerWaitsForTheWorktreeItsHolderTookTest =
    workerThenHolderRemoved.then(stepBegins(1)).then(stepEnds(1)).then(restores(3)).fail()

  run aWorkerComesBackToTheWorktreeItsHolderBroughtBackTest =
    workerThenHolderRemoved
      .then(stepBegins(1))
      .then(stepEnds(1))
      .then(restores(1))
      .then(restores(3))
      .expect(w.worker == 3 and w.hold.get(1) and w.hold.get(3))

  // The worker comes back to work in the worktree that stayed.
  run aRestoredWorkerWorksThereAgainTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(restores(3))
      .expect(w.worker == 3 and w.hold.get(1) and w.hold.get(3) and w.tree == Present)

  // The removals of a worker and its worktree's only holder, run together,
  // each keep the worktree for the other.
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

  // The record transaction that ends last finds the worktree left behind
  // and refuses.
  run theLastOfConcurrentRemovalsRefusesTest =
    concurrentRemovalsOfWorkerAndHolder.then(stepEnds(1)).fail()

  // A worker whose worktree went with it comes back as its worker, and
  // its next removal takes the worktree again.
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

  // The holder's next removal takes the worktree.
  run aRetryAfterConcurrentRemovalsTakesTheWorktreeTest =
    concurrentRemovalsOfWorkerAndHolder
      .then(fails(1))
      .then(begins(1))
      .then(stepBegins(1))
      .then(stepEnds(1))
      .expect(w.tree == Gone and w.treeKept.tree and w.kept.get(1).names)

  // `shoal worktree rm` of a worktree a space works in and another holds
  // takes it from both, and its restore gives it back to both.
  run aWorktreeRemovedForEverySpaceComesBackTest =
    start(3, Set(1))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removedForAll)
      .expect(w.tree == Gone and w.worker == 0 and not(w.hold.get(1))
        and w.treeKept.worker == 3 and w.treeKept.hold.get(1))
      .then(restoresTree(1, true))
      .expect(w.tree == Present and w.worker == 3 and w.hold.get(1) and w.hold.get(3))

  // Git's deletion fails after the record was kept: the worktree stays,
  // its record goes, and no restore takes it.
  run aFailedRemovalForEverySpaceForgetsItsRecordTest =
    start(3, Set(1))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removalForAllFails)
      .expect(w.tree == Present and not(w.treeKept.tree))
      .then(restoresTree(1, true))
      .fail()

  // A worker with a saved agent gets its write access and hold back, but
  // works elsewhere until its agent moves there.
  run aWorkerWithASavedAgentHoldsItsRestoredWorktreeTest =
    start(3, Set(1))
      .then(removesForAll)
      .then(keepsForAll)
      .then(removedForAll)
      .then(restoresTree(1, false))
      .expect(w.tree == Present and w.worker == 0 and w.hold.get(3)
        and w.access.get(3) == Write and w.hold.get(1))

  // With only a reader left, nothing would keep the worktree, so its
  // restore is refused.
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

  // While `shoal worktree rm` holds the worktree, the last holder's removal
  // cannot take it, and its record transaction refuses.
  run aHolderCannotTakeAWorktreeRemovedForEverySpaceTest =
    workerThenHolderRemoved
      .then(removesForAll)
      .then(stepBegins(1))
      .fail()

  // A worker's restore refuses a worktree held for its removal for every
  // space.
  run aWorkerWaitsForAWorktreeRemovedForEverySpaceTest =
    start(3, Set(1))
      .then(begins(3))
      .then(stepBegins(3))
      .then(stepEnds(3))
      .then(removesForAll)
      .then(restores(3))
      .fail()
}
