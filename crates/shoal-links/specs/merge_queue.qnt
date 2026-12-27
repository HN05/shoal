// The action `decide` models `crates/shoal-links/src/merge_queue/decide.rs`.
// A push names the value it expects of each ref it changes, and Git checks
// none of a ref it leaves unchanged. So the queue's record is its lock: each
// push changes it, and `act` applies a step decided on an older snapshot only
// while the record is as that snapshot read it. The spec leaves out drafts,
// other bases, replay conflicts, sensitive files changed on both sides and
// merge gates, which unit tests cover.
module merge_queue {
  type PrHead = { pr: int, head: int }

  // The default branch's commit at version `base` with `prs` replayed onto
  // it. A commit the user pushes to the default branch replays no PRs.
  type Commit = { base: int, prs: List[PrHead] }

  // A CI run on the queue branch, which a push that moves the branch starts.
  type Run = { id: int, tip: Commit }

  type Label = Unlabelled | Labelled({ at: int, head: int })

  type PrState = Open | Merged(Commit)

  type Checks = Pending | Passed | Failed

  type Branch = NoBranch | At(Commit)

  // The record names the tip it claims, and a land rewrites it as landing so
  // that a push that expects it as it was fails. `after` is the newest run
  // before the push that wrote it.
  type Record =
    | NoRecord
    | Recorded({ tip: Commit, base: int, prs: List[PrHead], landing: bool, after: int })

  type Queue = { branch: Branch, record: Record }

  type Reason =
    | HeadMoved
    | OwnChecksFailed
    | CandidateFailed(Commit)
    | EarlierHeadLanded(Commit)

  type Step =
    | Wait
    | RemoveLabel({ pr: int, reason: Reason })
    | Unlabel(int)
    | Start(Commit)
    | Replace(Commit)
    | Land({ base: Commit, tip: Commit })
    | MarkMerged({ pr: int, commit: Commit })
    | DeleteQueueBranch
    | CancelRuns(Set[int])

  // A machine pushes with the queue its snapshot read as the expected value.
  type Decision = Idle | Decided({ step: Step, read: Queue })

  pure val EMPTY: Queue = { branch: NoBranch, record: NoRecord }

  pure def decided(decision: Decision): { step: Step, read: Queue } = match decision {
    | Idle => { step: Wait, read: EMPTY }
    | Decided(taken) => taken
  }

  type Forge = {
    history: List[Commit],
    heads: int -> int,
    labels: int -> Label,
    prStates: int -> PrState,
    checks: int -> Checks,
    clock: int,
    queue: Queue,
    passed: Set[Commit],
    failed: Set[Commit],
    // The PRs whose read fails, such as one deleted on the forge.
    unread: Set[int],
    // The unfinished runs.
    runs: Set[Run],
    newestRun: int,
    // The run whose cancellation a commit without a result shows. It stays
    // after another push of the commit, until that push's run reports.
    cancelled: Set[Run],
  }

  pure val PRS = [1, 2, 3]
  pure val MACHINES = Set("a", "b")
  pure val BATCH_SIZE = 3
  pure val LAST_HEAD = 1
  pure val USER_VERSIONS = 3
  // No candidate replays onto a negative version.
  pure val FORGED: Commit = { base: -1, prs: [] }

  var forge: Forge
  var decisions: str -> Decision
  // Ghost: a machine decided to push a candidate whose gating check failed.
  var pushedFailed: bool
  // Ghost: a machine decided a step on a PR it could not read.
  var touchedUnread: bool
  // Ghost: a machine decided to remove a PR for a candidate that neither
  // failed nor had the newest of its runs cancelled.
  var blamedWrongly: bool
  // Ghost: the queue cancelled a run that its batch in flight waits for.
  var cancelledBatchRun: bool

  // Helpers over the forge's state.

  pure def last(list: List[a]): a = list[length(list) - 1]

  pure def headVersion(f: Forge): int = length(f.history) - 1

  pure def isOpen(f: Forge, pr: int): bool = f.prStates.get(pr) == Open

  pure def labelled(f: Forge, pr: int): bool = f.labels.get(pr) != Unlabelled

  pure def readable(f: Forge, pr: int): bool = not(f.unread.contains(pr))

  pure def labelTime(f: Forge, pr: int): int = match f.labels.get(pr) {
    | Unlabelled => -1
    | Labelled(label) => label.at
  }

  pure def candidate(base: int, prs: List[PrHead]): Commit = { base: base, prs: prs }

  pure def recordOf(commit: Commit, after: int): Record =
    Recorded({ tip: commit, base: commit.base, prs: commit.prs, landing: false, after: after })

  pure def recordedAfter(f: Forge): int = match f.queue.record {
    | NoRecord => 0
    | Recorded(record) => record.after
  }

  pure def holds(history: List[Commit], commit: Commit): bool =
    history.foldl(false, (found, held) => found or (
      held.base == commit.base
        and length(commit.prs) <= length(held.prs)
        and held.prs.slice(0, length(commit.prs)) == commit.prs
    ))

  // The decision, in the order of `decide::next`.

  type Next = Undecided | Decides(Step)

  type Fate = Keep | Remove(Reason) | Silently

  type Pick = Trying(int) | Picked(Commit) | Rejects(Step)

  // Models `decide::labelled`; label times never tie, since the clock counts.
  pure def labelledPrs(f: Forge): List[int] =
    PRS.foldl([], (sorted, pr) =>
      if (readable(f, pr) and labelled(f, pr)) {
        val before = length(sorted.select(other => labelTime(f, other) < labelTime(f, pr)))
        sorted.slice(0, before).append(pr).concat(sorted.slice(before, length(sorted)))
      } else sorted)

  // Models `decide::queue`.
  pure def queue(f: Forge): List[int] = labelledPrs(f).select(pr => isOpen(f, pr))

  // Models `decide::removal`.
  pure def fate(f: Forge, pr: int): Fate = match f.labels.get(pr) {
    | Unlabelled => Keep
    | Labelled(label) =>
      if (f.prStates.get(pr) != Open) Silently
      else if (label.head != f.heads.get(pr)) Remove(HeadMoved)
      else if (f.checks.get(pr) == Failed) Remove(OwnChecksFailed)
      else Keep
  }

  // Models `decide::remove_first_unqueued`.
  pure def firstRemoval(f: Forge): Next =
    labelledPrs(f).foldl(Undecided, (found, pr) =>
      if (found != Undecided) found
      else match fate(f, pr) {
        | Keep => Undecided
        | Remove(reason) => Decides(RemoveLabel({ pr: pr, reason: reason }))
        | Silently => Decides(Unlabel(pr))
      })

  // Models `verify::verify`: the record replays PRs, and the candidate
  // rebuilt from its inputs is the tip it claims.
  pure def verified(f: Forge): bool = match f.queue.record {
    | NoRecord => false
    | Recorded(record) =>
      length(record.prs) > 0 and record.tip == candidate(record.base, record.prs)
  }

  // Only a verified record reads its tip.
  pure def recordedTip(f: Forge): Commit = match f.queue.record {
    | NoRecord => FORGED
    | Recorded(record) => record.tip
  }

  pure def recordedPrs(f: Forge): List[PrHead] = recordedTip(f).prs

  pure def landedTip(f: Forge): bool = verified(f) and holds(f.history, recordedTip(f))

  // Models `decide::Standing`.
  type Standing = Current | UnreadHeld | Stale

  pure def worse(a: Standing, b: Standing): Standing =
    if (a == Stale or b == Stale) Stale
    else if (a == UnreadHeld or b == UnreadHeld) UnreadHeld
    else Current

  // Models `decide::recorded_standing`. The list of queued PRs still names
  // an unread PR that is open and labelled.
  pure def recordedStanding(f: Forge, recorded: PrHead): Standing =
    if (not(readable(f, recorded.pr)))
      if (isOpen(f, recorded.pr) and labelled(f, recorded.pr)) UnreadHeld else Stale
    else if (isOpen(f, recorded.pr)
      and labelled(f, recorded.pr)
      and f.heads.get(recorded.pr) == recorded.head
      and fate(f, recorded.pr) == Keep) Current
    else Stale

  // Models `decide::standing` of a verified tip.
  pure def standing(f: Forge): Standing =
    if (verified(f)
      and f.queue.branch == At(recordedTip(f))
      and recordedTip(f).base == headVersion(f))
      recordedPrs(f).foldl(Current, (sofar, recorded) => worse(sofar, recordedStanding(f, recorded)))
    else Stale

  // Models `decide::verdict`: a cancelled run counts only if it started after
  // run `after`.
  pure def fails(f: Forge, commit: Commit, after: int): bool =
    f.failed.contains(commit)
      or f.cancelled.exists(r => r.tip == commit and r.id > after)

  // Models `decide::pick_batch`: each round halves after a failure, so as
  // many rounds as PRs suffice.
  pure def pick(f: Forge, prs: List[PrHead]): Pick =
    prs.foldl(Trying(length(prs)), (state, _) => match state {
      | Trying(count) => {
        val built = candidate(headVersion(f), prs.slice(0, count))
        // The push tests the candidate anew, whatever was cancelled before.
        if (not(fails(f, built, f.newestRun))) Picked(built)
        else if (count == 1)
          Rejects(RemoveLabel({ pr: prs[0].pr, reason: CandidateFailed(built) }))
        else Trying((count + 1) / 2)
      }
      | _ => state
    })

  // Models `decide::new_batch`.
  pure def newBatch(f: Forge): Pick = {
    val admitted = queue(f).select(pr => f.checks.get(pr) == Passed)
    val front = admitted.slice(0, if (length(admitted) < BATCH_SIZE) length(admitted) else BATCH_SIZE)
    pick(f, front.foldl([], (heads, pr) => heads.append({ pr: pr, head: f.heads.get(pr) })))
  }

  // Models `decide::continue_batch`.
  pure def continueBatch(f: Forge): Step = {
    val tip = recordedTip(f)
    if (f.passed.contains(tip)) Land({ base: f.history[tip.base], tip: tip })
    else if (not(fails(f, tip, recordedAfter(f)))) Wait
    else if (length(tip.prs) == 1)
      RemoveLabel({ pr: tip.prs[0].pr, reason: CandidateFailed(tip) })
    else match pick(f, tip.prs.slice(0, (length(tip.prs) + 1) / 2)) {
      | Picked(batch) => Replace(batch)
      | Rejects(step) => step
      | Trying(_) => Wait
    }
  }

  // Models `decide::finish_landing`.
  pure def finishLanding(f: Forge): Step = {
    val tip = recordedTip(f)
    val found = range(0, length(tip.prs)).foldl(Undecided, (found, i) =>
      if (found != Undecided) found
      else if (not(readable(f, tip.prs[i].pr))) Undecided
      else {
        val recorded = tip.prs[i]
        val replayed = candidate(tip.base, tip.prs.slice(0, i + 1))
        val sameHead = f.heads.get(recorded.pr) == recorded.head
        if (isOpen(f, recorded.pr) and sameHead)
          Decides(MarkMerged({ pr: recorded.pr, commit: replayed }))
        else if (labelled(f, recorded.pr))
          if (sameHead) Decides(Unlabel(recorded.pr))
          else Decides(RemoveLabel({ pr: recorded.pr, reason: EarlierHeadLanded(replayed) }))
        else Undecided
      })
    match found {
      | Decides(step) => step
      | Undecided =>
        if (not(holdsUnread(f, tip))) DeleteQueueBranch
        else Wait
    }
  }

  // Models `decide::cancel_replaced_runs`.
  pure def cancelReplacedRuns(f: Forge): Step = {
    val replaced = f.runs.filter(r =>
      f.queue.branch != At(r.tip) and not(holds(f.history, r.tip)))
    if (replaced == Set()) Wait else CancelRuns(replaced.map(r => r.id))
  }

  // Models `decide::decide`.
  pure def decision(f: Forge): Step = {
    val found = nextStep(f)
    if (found == Wait) cancelReplacedRuns(f) else found
  }

  // Models `decide::next`.
  pure def nextStep(f: Forge): Step =
    if (landedTip(f)) finishLanding(f)
    else match firstRemoval(f) {
      | Decides(step) => step
      | Undecided => match standing(f) {
        | Current => continueBatch(f)
        | UnreadHeld => Wait
        | Stale => match newBatch(f) {
          | Picked(batch) =>
            if (f.queue == EMPTY) Start(batch)
            // A push that leaves the branch where it is starts no run.
            else if (f.queue.branch == At(batch)) DeleteQueueBranch
            else Replace(batch)
          | Rejects(step) => step
          | Trying(_) => if (f.queue == EMPTY) Wait else DeleteQueueBranch
        }
      }
    }

  pure def pushesFailed(f: Forge, step: Step): bool = match step {
    | Start(batch) => f.failed.contains(batch)
    | Replace(batch) => f.failed.contains(batch)
    | _ => false
  }

  pure def holdsUnread(f: Forge, commit: Commit): bool =
    commit.prs.foldl(false, (found, pr) => found or not(readable(f, pr.pr)))

  // Whether `step` changes an unread PR, or a batch that holds one.
  pure def touchesUnread(f: Forge, step: Step): bool = match step {
    | Wait => false
    | RemoveLabel(removal) => not(readable(f, removal.pr))
    | Unlabel(pr) => not(readable(f, pr))
    | Start(batch) => holdsUnread(f, batch)
    | Replace(batch) => holdsUnread(f, batch)
    | Land(land) => holdsUnread(f, land.tip)
    | MarkMerged(merge) => not(readable(f, merge.pr))
    | DeleteQueueBranch => verified(f) and holdsUnread(f, recordedTip(f)) and landedTip(f)
    | CancelRuns(_) => false
  }

  pure def blamesWrongly(f: Forge, step: Step): bool = match step {
    | RemoveLabel(removal) => match removal.reason {
      | CandidateFailed(tip) =>
        not(f.failed.contains(tip))
          and not(f.cancelled.exists(r => r.tip == tip
            and not(f.runs.exists(later => later.tip == tip and later.id > r.id))))
      | _ => false
    }
    | _ => false
  }

  pure def cancelsBatchRun(f: Forge, step: Step): bool = match step {
    | CancelRuns(ids) => f.runs.exists(r =>
        ids.contains(r.id) and f.queue.branch == At(r.tip) and r.id > recordedAfter(f))
    | _ => false
  }

  pure def landing(record: Record): Record = match record {
    | NoRecord => NoRecord
    | Recorded(held) => Recorded({ ...held, landing: true })
  }

  pure def pushed(f: Forge, batch: Commit): Forge = {
    val written = { branch: At(batch), record: recordOf(batch, f.newestRun) }
    if (f.queue.branch == At(batch)) { ...f, queue: written }
    else {
      ...f,
      queue: written,
      runs: f.runs.union(Set({ id: f.newestRun + 1, tip: batch })),
      newestRun: f.newestRun + 1,
    }
  }

  // A commit that has a result keeps it. Of several cancelled runs of one
  // commit, it shows the newest.
  pure def cancelRuns(f: Forge, ids: Set[int]): Forge = {
    val stopped = f.runs.filter(r => ids.contains(r.id))
    val shown = stopped.filter(r =>
      not(f.passed.contains(r.tip)) and not(f.failed.contains(r.tip))
        and not(stopped.exists(later => later.tip == r.tip and later.id > r.id)))
    {
      ...f,
      runs: f.runs.exclude(stopped),
      cancelled: f.cancelled.filter(r => not(shown.exists(new => new.tip == r.tip))).union(shown),
    }
  }

  // What the forge does with a step: a push fails unless each ref it changes
  // is as `read` says.
  pure def applied(f: Forge, step: Step, read: Queue): Forge = match step {
    | Wait => f
    | RemoveLabel(removal) => { ...f, labels: f.labels.set(removal.pr, Unlabelled) }
    | Unlabel(pr) => { ...f, labels: f.labels.set(pr, Unlabelled) }
    | Start(batch) => if (f.queue == read) pushed(f, batch) else f
    | Replace(batch) => if (f.queue == read) pushed(f, batch) else f
    | Land(land) =>
      if (last(f.history) == land.base and f.queue.record == read.record) {
        ...f,
        history: f.history.append(land.tip),
        queue: { ...f.queue, record: landing(read.record) },
      }
      else f
    | MarkMerged(merge) =>
      if (isOpen(f, merge.pr)) { ...f, prStates: f.prStates.set(merge.pr, Merged(merge.commit)) }
      else f
    | DeleteQueueBranch => if (f.queue == read) { ...f, queue: EMPTY } else f
    | CancelRuns(ids) => cancelRuns(f, ids)
  }

  action init = all {
    forge' = {
      history: [{ base: 0, prs: [] }],
      heads: Set(1, 2, 3).mapBy(_ => 0),
      labels: Set(1, 2, 3).mapBy(_ => Unlabelled),
      prStates: Set(1, 2, 3).mapBy(_ => Open),
      checks: Set(1, 2, 3).mapBy(_ => Pending),
      clock: 0,
      queue: EMPTY,
      passed: Set(),
      failed: Set(),
      unread: Set(),
      runs: Set(),
      newestRun: 0,
      cancelled: Set(),
    },
    decisions' = MACHINES.mapBy(_ => Idle),
    pushedFailed' = false,
    touchedUnread' = false,
    blamedWrongly' = false,
    cancelledBatchRun' = false,
  }

  action changeForge(f: Forge): bool = all {
    forge' = f,
    decisions' = decisions,
    pushedFailed' = pushedFailed,
    touchedUnread' = touchedUnread,
    blamedWrongly' = blamedWrongly,
    cancelledBatchRun' = cancelledBatchRun,
  }

  // A machine reads the forge and decides; Rust builds the candidates the
  // decision asks for in between.
  action decideBy(machine: str): bool = all {
      decisions.get(machine) == Idle,
      decisions' = decisions.set(machine, Decided({ step: decision(forge), read: forge.queue })),
      pushedFailed' = (pushedFailed or pushesFailed(forge, decision(forge))),
      touchedUnread' = (touchedUnread or touchesUnread(forge, decision(forge))),
      blamedWrongly' = (blamedWrongly or blamesWrongly(forge, decision(forge))),
      cancelledBatchRun' = cancelledBatchRun,
      forge' = forge,
  }

  action decide = {
    nondet machine = oneOf(MACHINES)
    decideBy(machine)
  }

  action actBy(machine: str): bool = all {
      decisions.get(machine) != Idle,
      forge' = applied(forge, decided(decisions.get(machine)).step, decided(decisions.get(machine)).read),
      decisions' = decisions.set(machine, Idle),
      pushedFailed' = pushedFailed,
      touchedUnread' = touchedUnread,
      blamedWrongly' = blamedWrongly,
      cancelledBatchRun' =
        (cancelledBatchRun or cancelsBatchRun(forge, decided(decisions.get(machine)).step)),
  }

  action act = {
    nondet machine = oneOf(MACHINES)
    actBy(machine)
  }

  // A machine that restarts drops the step it decided and has not taken.
  action restartOf(machine: str): bool = all {
    decisions.get(machine) != Idle,
    decisions' = decisions.set(machine, Idle),
    forge' = forge,
    pushedFailed' = pushedFailed,
    touchedUnread' = touchedUnread,
    blamedWrongly' = blamedWrongly,
    cancelledBatchRun' = cancelledBatchRun,
  }

  action restart = {
    nondet machine = oneOf(MACHINES)
    restartOf(machine)
  }

  // The forge refuses a step until someone changes something, such as a
  // push to a protected branch or a mark where the repository disallows
  // marking PRs merged. It changes nothing, and the queue stops until a
  // later round finds the forge willing.
  action refusedBy(machine: str): bool = all {
    decided(decisions.get(machine)).step != Wait,
    decisions' = decisions.set(machine, Idle),
    forge' = forge,
    pushedFailed' = pushedFailed,
    touchedUnread' = touchedUnread,
    blamedWrongly' = blamedWrongly,
    cancelledBatchRun' = cancelledBatchRun,
  }

  action refused = {
    nondet machine = oneOf(MACHINES)
    refusedBy(machine)
  }

  action labelAddedTo(pr: int): bool = all {
      isOpen(forge, pr),
      not(labelled(forge, pr)),
      changeForge({
        ...forge,
        labels: forge.labels.set(pr, Labelled({ at: forge.clock, head: forge.heads.get(pr) })),
        clock: forge.clock + 1,
      }),
  }

  action labelAdded = {
    nondet pr = oneOf(Set(1, 2, 3))
    labelAddedTo(pr)
  }

  action labelRemovedFrom(pr: int): bool = all {
    labelled(forge, pr),
    changeForge({ ...forge, labels: forge.labels.set(pr, Unlabelled) }),
  }

  action labelRemoved = {
    nondet pr = oneOf(Set(1, 2, 3))
    labelRemovedFrom(pr)
  }

  action prPushedTo(pr: int): bool = all {
      isOpen(forge, pr),
      forge.heads.get(pr) < LAST_HEAD,
      changeForge({
        ...forge,
        heads: forge.heads.set(pr, forge.heads.get(pr) + 1),
        checks: forge.checks.set(pr, Pending),
      }),
  }

  action prPushed = {
    nondet pr = oneOf(Set(1, 2, 3))
    prPushedTo(pr)
  }

  action ownChecksFinishFor(pr: int, passes: bool): bool = all {
    forge.checks.get(pr) == Pending,
    changeForge({ ...forge, checks: forge.checks.set(pr, if (passes) Passed else Failed) }),
  }

  action ownChecksFinish = {
    nondet pr = oneOf(Set(1, 2, 3))
    nondet passes = oneOf(Set(true, false))
    ownChecksFinishFor(pr, passes)
  }

  // The user, a release or the forge's merge button moves the default branch.
  action defaultMoved = all {
    length(forge.history) <= USER_VERSIONS,
    changeForge({
      ...forge,
      history: forge.history.append({ base: length(forge.history), prs: [] }),
    }),
  }

  pure def branchCommit(f: Forge): Commit = match f.queue.branch {
    | NoBranch => FORGED
    | At(commit) => commit
  }

  pure def reported(f: Forge): Forge =
    { ...f, cancelled: f.cancelled.filter(r => r.tip != branchCommit(f)) }

  // CI reports the gating checks of the queue branch's commit. Its run may go
  // on with other jobs.
  action ciFinishesWith(passes: bool): bool = all {
    forge.queue.branch != NoBranch,
    not(forge.passed.contains(branchCommit(forge))),
    not(forge.failed.contains(branchCommit(forge))),
    changeForge(
      if (passes) { ...reported(forge), passed: forge.passed.union(Set(branchCommit(forge))) }
      else { ...reported(forge), failed: forge.failed.union(Set(branchCommit(forge))) }
    ),
  }

  action ciFinishes = {
    nondet passes = oneOf(Set(true, false))
    ciFinishesWith(passes)
  }

  action ciRerunPasses = all {
    forge.queue.branch != NoBranch,
    forge.failed.contains(branchCommit(forge)),
    changeForge({
      ...forge,
      passed: forge.passed.union(Set(branchCommit(forge))),
      failed: forge.failed.exclude(Set(branchCommit(forge))),
    }),
  }

  action runEndsOf(ciRun: Run): bool = all {
    forge.runs.contains(ciRun),
    changeForge({ ...forge, runs: forge.runs.exclude(Set(ciRun)) }),
  }

  action runEnds = {
    nondet ciRun = oneOf(forge.runs)
    runEndsOf(ciRun)
  }

  // The user, the forge's time limit or a newer run of the same concurrency
  // group cancels a run.
  action runCancelledOf(ciRun: Run): bool = all {
    forge.runs.contains(ciRun),
    changeForge(cancelRuns(forge, Set(ciRun.id))),
  }

  action runCancelled = {
    nondet ciRun = oneOf(forge.runs)
    runCancelledOf(ciRun)
  }

  pure def isLanding(f: Forge): bool = match f.queue.record {
    | NoRecord => false
    | Recorded(record) => record.landing
  }

  // Anyone who can push writes the queue branch and a record that claims a
  // batch the branch does not hold. One who overwrites a landing record
  // leaves its PRs open, as one who pushes the default branch could, which
  // the spec leaves out.
  action queueForged = all {
    not(isLanding(forge)),
    forge.queue.branch != At(FORGED),
    changeForge({
      ...forge,
      queue: {
        branch: At(FORGED),
        record: Recorded({
          tip: FORGED,
          base: headVersion(forge),
          prs: [{ pr: 1, head: forge.heads.get(1) }],
          landing: false,
          after: 0,
        }),
      },
    }),
  }

  // Someone moves the queue branch and leaves its record.
  action queueBranchMoved = all {
    forge.queue.branch != At(FORGED),
    changeForge({ ...forge, queue: { ...forge.queue, branch: At(FORGED) } }),
  }

  // A read of the PR fails, round after round, as for a revoked login or
  // a PR deleted on the forge, until it reads again.
  action readFailsFor(pr: int): bool = all {
    readable(forge, pr),
    changeForge({ ...forge, unread: forge.unread.union(Set(pr)) }),
  }

  action readFails = {
    nondet pr = oneOf(Set(1, 2, 3))
    readFailsFor(pr)
  }

  action readRecoversFor(pr: int): bool = all {
    not(readable(forge, pr)),
    changeForge({ ...forge, unread: forge.unread.exclude(Set(pr)) }),
  }

  action readRecovers = {
    nondet pr = oneOf(Set(1, 2, 3))
    readRecoversFor(pr)
  }

  // Someone deletes the record and leaves the queue branch. One who deletes a
  // landing record leaves its PRs open, as `queueForged` says.
  action recordLost = all {
    not(isLanding(forge)),
    forge.queue.record != NoRecord,
    changeForge({ ...forge, queue: { ...forge.queue, record: NoRecord } }),
  }

  action step = any {
    decide,
    act,
    restart,
    refused,
    labelAdded,
    labelRemoved,
    prPushed,
    ownChecksFinish,
    defaultMoved,
    ciFinishes,
    ciRerunPasses,
    runEnds,
    runCancelled,
    queueForged,
    queueBranchMoved,
    readFails,
    readRecovers,
    recordLost,
  }

  val defaultMovesOnlyToPassedCandidates =
    forge.history.foldl(true, (ok, commit) =>
      ok and (commit.prs == [] or forge.passed.contains(commit)))

  val prsMergeOnlyAtHeldCommits =
    PRS.foldl(true, (ok, pr) => ok and match forge.prStates.get(pr) {
      | Open => true
      | Merged(commit) => holds(forge.history, commit) and last(commit.prs).pr == pr
    })

  val queuedPrsLeaveOnlyByLosingTheirLabel =
    forge.queue == EMPTY implies PRS.foldl(true, (ok, pr) =>
      ok and (isOpen(forge, pr) or not(labelled(forge, pr))))

  val failedCandidatesAreNeverPushedAgain = not(pushedFailed)

  val prsLeaveOnlyForTheirOwnCandidatesFailure = not(blamedWrongly)

  val theBatchKeepsItsRuns = not(cancelledBatchRun)

  // Nothing would report on such a batch, which would hold up the queue. One
  // that holds an unread PR waits for its read, whatever its runs did.
  val noBatchWaitsForACancelledRun =
    (standing(forge) == Current
      and forge.cancelled.exists(r => r.tip == recordedTip(forge) and r.id == forge.newestRun))
      implies nextStep(forge) != Wait

  pure def replays(commit: Commit, pr: PrHead): bool =
    commit.prs.foldl(false, (found, replayed) => found or replayed == pr)

  val landedPrsMergeOrAreLanding =
    PRS.foldl(true, (ok, pr) => {
      val current = { pr: pr, head: forge.heads.get(pr) }
      val landed = forge.history.foldl(false, (found, commit) => found or replays(commit, current))
      ok and (not(landed and isOpen(forge, pr)) or match forge.queue.record {
        | NoRecord => false
        | Recorded(record) => record.landing and replays(record.tip, current)
      })
    })

  val unreadPrsAreLeftAlone = not(touchedUnread)

  val invariants = and {
    defaultMovesOnlyToPassedCandidates,
    prsMergeOnlyAtHeldCommits,
    queuedPrsLeaveOnlyByLosingTheirLabel,
    failedCandidatesAreNeverPushedAgain,
    landedPrsMergeOrAreLanding,
    unreadPrsAreLeftAlone,
    prsLeaveOnlyForTheirOwnCandidatesFailure,
    theBatchKeepsItsRuns,
    noBatchWaitsForACancelledRun,
  }

  action queued(pr: int): bool = labelAddedTo(pr).then(ownChecksFinishFor(pr, true))

  action takes(machine: str): bool = decideBy(machine).then(actBy(machine))

  run aMachineFinishesTheLandingAnotherStartedTest =
    init
      .then(queued(1)).then(queued(2))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(takes("a"))
      .expect(length(forge.history) == 2 and invariants)
      .then(decideBy("a"))
      .then(restartOf("a"))
      .then(takes("b")).then(takes("b")).then(takes("b")).then(takes("b"))
      .expect(forge.prStates.get(1) != Open and forge.prStates.get(2) != Open)
      .then(takes("b"))
      .expect(forge.queue == EMPTY and not(labelled(forge, 1)) and invariants)

  run aFailedBatchHalvesAndItsFaultyPrLeavesTest =
    init
      .then(queued(1)).then(queued(2)).then(queued(3))
      .then(takes("a"))
      .expect(length(branchCommit(forge).prs) == 3)
      .then(ciFinishesWith(false))
      .then(takes("a"))
      .expect(length(branchCommit(forge).prs) == 2)
      .then(ciFinishesWith(false))
      .then(takes("a"))
      .expect(length(branchCommit(forge).prs) == 1)
      .then(ciFinishesWith(false))
      .then(takes("a"))
      .expect(not(labelled(forge, 1)) and isOpen(forge, 1) and invariants)

  run aStaleDecisionCannotLandTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(decideBy("b"))
      .then(defaultMoved)
      .then(actBy("b"))
      .expect(length(forge.history) == 2 and forge.history[1].prs == [] and invariants)

  run aForgedQueueNeverLandsTest =
    init
      .then(queued(1))
      .then(queueForged)
      .then(ciFinishesWith(true))
      .then(takes("a"))
      .expect(branchCommit(forge) != FORGED and length(forge.history) == 1 and invariants)

  run aLandingFinishesWhateverTheQueueBranchHoldsTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(takes("a"))
      .then(queueBranchMoved)
      .then(takes("b")).then(takes("b")).then(takes("b"))
      .expect(forge.queue == EMPTY and forge.prStates.get(1) != Open and invariants)

  run aRefusedMarkKeepsTheLandingUntilAMarkSucceedsTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(takes("a"))
      .then(decideBy("a"))
      .then(refusedBy("a"))
      .expect(isLanding(forge) and isOpen(forge, 1) and invariants)
      .then(takes("b")).then(takes("b")).then(takes("b"))
      .expect(forge.queue == EMPTY and not(isOpen(forge, 1)) and invariants)

  run aReplaceDecidedBeforeALandFailsTest =
    init
      .then(queued(1)).then(queued(2))
      .then(takes("a"))
      .then(labelRemovedFrom(2))
      .then(decideBy("a"))
      .then(labelAddedTo(2))
      .then(ciFinishesWith(true))
      .then(takes("b"))
      .expect(landedTip(forge))
      .then(actBy("a"))
      .expect(length(branchCommit(forge).prs) == 2 and invariants)

  run anUnreadPrLeavesTheOthersToLandTest =
    init
      .then(queued(1)).then(queued(2))
      .then(readFailsFor(1))
      .then(takes("a"))
      .expect(branchCommit(forge).prs == [{ pr: 2, head: 0 }])
      .then(ciFinishesWith(true))
      .then(takes("a")).then(takes("a")).then(takes("a")).then(takes("a"))
      .expect(forge.queue == EMPTY and not(isOpen(forge, 2)) and invariants)
      .expect(isOpen(forge, 1) and labelled(forge, 1))

  run aBatchWaitsForAPrItCannotReadTest =
    init
      .then(queued(1)).then(queued(2))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(readFailsFor(1))
      .then(takes("a"))
      .expect(length(forge.history) == 1 and length(branchCommit(forge).prs) == 2 and invariants)
      .then(readRecoversFor(1))
      .then(takes("a"))
      .expect(length(forge.history) == 2 and invariants)

  run aLandingKeepsItsRecordForAPrItCannotReadTest =
    init
      .then(queued(1)).then(queued(2))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(takes("a"))
      .then(readFailsFor(1))
      .then(takes("a")).then(takes("a")).then(takes("a"))
      .expect(isLanding(forge) and isOpen(forge, 1) and not(isOpen(forge, 2)) and invariants)
      .then(readRecoversFor(1))
      .then(takes("a")).then(takes("a")).then(takes("a"))
      .expect(forge.queue == EMPTY and not(isOpen(forge, 1)) and invariants)

  run aPrLabelledAgainAfterItsRunWasCancelledLandsTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(labelRemovedFrom(1))
      .then(takes("a"))
      .expect(forge.queue == EMPTY and size(forge.runs) == 1)
      .then(takes("a"))
      .expect(forge.runs == Set() and size(forge.cancelled) == 1)
      .then(labelAddedTo(1))
      .then(takes("a"))
      .expect(length(branchCommit(forge).prs) == 1 and decision(forge) == Wait)
      .then(ciFinishesWith(true))
      .then(takes("a"))
      .expect(landedTip(forge) and invariants)

  run aCancelDecidedBeforeANewPushSparesItsRunTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(labelRemovedFrom(1))
      .then(takes("a"))
      .then(decideBy("a"))
      .then(labelAddedTo(1))
      .then(takes("b"))
      .then(actBy("a"))
      .expect(forge.runs.map(r => r.id) == Set(2) and decision(forge) == Wait and invariants)

  run aBatchWhoseRecordWasLostIsPushedAnewTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(recordLost)
      .then(takes("a"))
      .expect(forge.queue == EMPTY)
      .then(takes("a"))
      .expect(forge.newestRun == 2 and decision(forge) == Wait)
      .then(runCancelledOf({ id: 2, tip: branchCommit(forge) }))
      .expect(decision(forge) != Wait and invariants)

  run aLandedCandidatesRunGoesOnTest =
    init
      .then(queued(1))
      .then(takes("a"))
      .then(ciFinishesWith(true))
      .then(takes("a")).then(takes("a")).then(takes("a")).then(takes("a"))
      .expect(forge.queue == EMPTY and size(forge.runs) == 1 and decision(forge) == Wait)
}
