// The order of file sync between a worktree's home and its replicas, as
// docs/design/spaces.md (File sync) says. A content is a number that one
// save writes; a deletion is a content too, so it needs no case of its own.
// `crates/shoal-spaces/src/specs/worktree_sync.rs` replays the traces
// against `crate::worktree_sync::decide`.
module worktree_sync {
  type Machine = str
  type File = str

  // Models `decide::Synced`: what a copy last took from the home.
  type Synced = { content: int, version: int }

  // Models `decide::Change`.
  type Change = { content: int, basedOn: int }

  // Models `decide::Taken`: the change of a file the home last applied
  // from a replica, so the replica can send it again after losing the
  // answer.
  type Taken = { change: Change, version: int }

  // Models `decide::Outcome`.
  type Outcome = Applied(int) | SetAside(Synced)

  // A request names the files the replica held back, which the home sends
  // again whatever their version.
  type Request = { seen: int, heldBack: Set[File], changes: File -> Change }
  type Answer = { seq: int, outcomes: File -> Outcome, updates: File -> Synced }

  type Stage = Idle | Asked | Answered

  // A replica runs one sync round at a time.
  type Round = { stage: Stage, request: Request, answer: Answer }

  type Phase = NoWait | SourceRound | AwaitAck | Acked | Done

  // A caller on `source` waits until `dest` has
  // applied every change the home ordered up to `target`.
  type Wait = {
    phase: Phase,
    source: Machine,
    dest: Machine,
    target: int,
    saved: Set[int],
    conflict: bool,
    // What the destination acknowledged it held back, and once the
    // acknowledgment arrived, what the caller hears.
    acked: Set[File],
    notApplied: Set[File],
  }

  pure val HOME = "home"
  pure val WRITERS = Set("r1", "r2")
  pure val READER = "r3"
  pure val REPLICAS = WRITERS.union(Set(READER))
  pure val MACHINES = REPLICAS.union(Set(HOME))
  pure val FILES = Set("a", "b")
  pure val FIRST_CONTENTS = Map("a" -> 1, "b" -> 2)
  pure val NO_WAIT = {
    phase: NoWait, source: HOME, dest: HOME, target: 0, saved: Set(), conflict: false,
    acked: Set(), notApplied: Set(),
  }
  pure val NO_REQUEST = { seen: 0, heldBack: Set(), changes: Map() }
  pure val IDLE = {
    stage: Idle, request: NO_REQUEST, answer: { seq: 0, outcomes: Map(), updates: Map() },
  }

  var homeOnline: bool
  var homeSeq: int
  var homeDisk: File -> int
  // Models the home's `sync_home` record: each file's content and version.
  var homeFiles: File -> Synced
  var taken: Machine -> (File -> Taken)
  var disk: Machine -> (File -> int)
  // Models a replica's `sync_replica` record.
  var synced: Machine -> (File -> Synced)
  var seen: Machine -> int
  var heldBack: Machine -> Set[File]
  var round: Machine -> Round
  // The contents a replica keeps aside on its kept refs.
  var kept: Machine -> Set[int]
  var wait: Wait
  var nextContent: int

  // History the invariants read, which no code keeps.
  var applied: Set[int]
  var overwritten: Set[int]
  var readerSaves: Set[int]
  var history: int -> (File -> int)
  // Who ever saved each file, and the files whose saves each replica kept
  // aside because the home's changed.
  var savers: File -> Set[Machine]
  var setAsideFiles: Machine -> Set[File]

  pure def contents(files: File -> Synced): File -> int =
    files.keys().mapBy(f => files.get(f).content)

  pure def versions(files: File -> Synced): File -> int =
    files.keys().mapBy(f => files.get(f).version)

  action init = {
    val first = FILES.mapBy(f => { content: FIRST_CONTENTS.get(f), version: 0 })
    all {
      homeOnline' = true,
      homeSeq' = 0,
      homeDisk' = FIRST_CONTENTS,
      homeFiles' = first,
      taken' = REPLICAS.mapBy(_ => Map()),
      disk' = REPLICAS.mapBy(_ => FIRST_CONTENTS),
      synced' = REPLICAS.mapBy(_ => first),
      seen' = REPLICAS.mapBy(_ => 0),
      heldBack' = REPLICAS.mapBy(_ => Set()),
      round' = REPLICAS.mapBy(_ => IDLE),
      kept' = REPLICAS.mapBy(_ => Set()),
      wait' = NO_WAIT,
      nextContent' = 3,
      applied' = Set(1, 2),
      overwritten' = Set(),
      readerSaves' = Set(),
      history' = Map(0 -> versions(first)),
      savers' = FILES.mapBy(_ => Set()),
      setAsideFiles' = REPLICAS.mapBy(_ => Set()),
    }
  }

  // The home's own changes, which always apply, as one change set.
  // Models `decide::own_change_set`.
  pure def scanned(seq: int, files: File -> Synced, onDisk: File -> int): (int, File -> Synced) = {
    val changed = FILES.filter(f => onDisk.get(f) != files.get(f).content)
    if (changed == Set()) (seq, files)
    else (seq + 1, FILES.mapBy(f =>
      if (changed.contains(f)) { content: onDisk.get(f), version: seq + 1 } else files.get(f)))
  }

  // Models `decide::ordered` and `decide::received`: a change based on the
  // home's version, or one that writes what the home has, applies; one
  // based on an older version loses, unless the home applied that change
  // before, or the home's file is still the replica's own change, which
  // this one replaces after the answer to it was lost.
  pure def ordered(current: Synced, last: File -> Taken, f: File, change: Change): str =
    if (change.content == current.content) "same"
    else if (last.keys().contains(f) and last.get(f).change == change) "taken"
    else if (change.basedOn >= current.version) "apply"
    else if (last.keys().contains(f) and last.get(f).version == current.version
        and change.basedOn >= last.get(f).change.basedOn) "apply"
    else "setAside"

  action unchangedReplicas = all {
    disk' = disk,
    synced' = synced,
    seen' = seen,
    heldBack' = heldBack,
    kept' = kept,
    setAsideFiles' = setAsideFiles,
  }

  action unchangedHome = all {
    homeSeq' = homeSeq,
    homeDisk' = homeDisk,
    homeFiles' = homeFiles,
    taken' = taken,
    history' = history,
    applied' = applied,
    savers' = savers,
  }

  // A party saves a file on a copy.
  action saveOn(m: Machine, f: File): bool = all {
    nextContent < 12,
    if (m == HOME) all {
      homeDisk' = homeDisk.set(f, nextContent),
      disk' = disk,
    } else all {
      homeDisk' = homeDisk,
      disk' = disk.setBy(m, d => d.set(f, nextContent)),
    },
    readerSaves' = if (m == READER) readerSaves.union(Set(nextContent)) else readerSaves,
    savers' = savers.setBy(f, s => s.union(Set(m))),
    setAsideFiles' = setAsideFiles,
    nextContent' = nextContent + 1,
    homeOnline' = homeOnline,
    homeSeq' = homeSeq,
    homeFiles' = homeFiles,
    taken' = taken,
    history' = history,
    applied' = applied,
    synced' = synced,
    seen' = seen,
    heldBack' = heldBack,
    round' = round,
    kept' = kept,
    wait' = wait,
    overwritten' = overwritten,
  }

  action save = {
    nondet m = MACHINES.oneOf()
    nondet f = FILES.oneOf()
    saveOn(m, f)
  }

  // The home's watcher reports its own saves.
  action homeScan = {
    val scan = scanned(homeSeq, homeFiles, homeDisk)
    all {
      homeSeq' = scan._1,
      homeFiles' = scan._2,
      taken' = taken,
      history' = history.put(scan._1, versions(scan._2)),
      applied' = applied.union(FILES.map(f => homeDisk.get(f))),
      homeDisk' = homeDisk,
      savers' = savers,
      homeOnline' = homeOnline,
      unchangedReplicas,
      round' = round,
      wait' = wait,
      nextContent' = nextContent,
      overwritten' = overwritten,
      readerSaves' = readerSaves,
    }
  }

  // What a replica's scan finds changed.
  pure def changedOn(d: File -> int, s: File -> Synced): Set[File] =
    FILES.filter(f => d.get(f) != s.get(f).content)

  // A replica's scan: a writer asks the home to apply what changed, and
  // the reader keeps its saves aside and takes the home's files back, as
  // `decide::leaving` says. A
  // round to an offline home fails at once.
  action scanOn(r: Machine): bool = {
    val changed = changedOn(disk.get(r), synced.get(r))
    val refused = if (r == READER) changed else Set()
    val sent = changed.exclude(refused)
    val request = {
      seen: seen.get(r),
      heldBack: heldBack.get(r),
      changes: sent.mapBy(f => {
        content: disk.get(r).get(f),
        basedOn: synced.get(r).get(f).version,
      }),
    }
    all {
      round.get(r).stage == Idle,
      round' = round.set(r, if (homeOnline) { ...IDLE, stage: Asked, request: request } else IDLE),
      kept' = kept.setBy(r, k => k.union(refused.map(f => disk.get(r).get(f)))),
      disk' = disk.setBy(r, d => FILES.mapBy(f =>
        if (refused.contains(f)) synced.get(r).get(f).content else d.get(f))),
      synced' = synced,
      seen' = seen,
      heldBack' = heldBack,
      setAsideFiles' = setAsideFiles,
      unchangedHome,
    }
  }

  action sendFrom(r: Machine): bool = all {
    scanOn(r),
    homeOnline' = homeOnline,
    wait' = wait,
    nextContent' = nextContent,
    overwritten' = overwritten,
    readerSaves' = readerSaves,
  }

  action send = {
    nondet r = REPLICAS.oneOf()
    sendFrom(r)
  }

  // The home decides from what it recorded, as its last scan took its own
  // saves, and writes a change only where its file still holds what it
  // recorded. Where a save of the home's own came since, the change loses
  // as to an older version, as `decide::written` says.
  action receiveFrom(r: Machine): bool = {
    val request = round.get(r).request
    val before = homeFiles
    val last = taken.get(r)
    val decided = request.changes.keys().mapBy(f =>
      ordered(before.get(f), last, f, request.changes.get(f)))
    val candidates = decided.keys().filter(f => decided.get(f) == "apply")
    val applying = candidates.filter(f => homeDisk.get(f) == before.get(f).content)
    val seq = if (applying == Set()) homeSeq else homeSeq + 1
    val after = FILES.mapBy(f =>
      if (applying.contains(f)) { content: request.changes.get(f).content, version: seq }
      else before.get(f))
    val answer = {
      seq: seq,
      outcomes: decided.keys().mapBy(f =>
        if (decided.get(f) == "taken") Applied(last.get(f).version)
        else if (applying.contains(f) or decided.get(f) == "same") Applied(after.get(f).version)
        else SetAside(after.get(f))),
      updates: FILES.filter(f =>
        after.get(f).version > request.seen or request.heldBack.contains(f))
        .mapBy(f => after.get(f)),
    }
    all {
      homeOnline,
      round.get(r).stage == Asked,
      round' = round.set(r, { ...round.get(r), stage: Answered, answer: answer }),
      homeSeq' = seq,
      homeFiles' = after,
      taken' = taken.setBy(r, t => applying.fold(t, (acc, f) =>
        acc.put(f, { change: request.changes.get(f), version: seq }))),
      homeDisk' = FILES.mapBy(f =>
        if (applying.contains(f)) request.changes.get(f).content else homeDisk.get(f)),
      history' = history.put(seq, versions(after)),
      applied' = applied.union(applying.map(f => request.changes.get(f).content)),
      overwritten' = overwritten.union(applying.map(f => homeDisk.get(f))),
      savers' = savers,
      homeOnline' = homeOnline,
      unchangedReplicas,
      wait' = wait,
      nextContent' = nextContent,
      readerSaves' = readerSaves,
    }
  }

  action receive = {
    nondet r = REPLICAS.oneOf()
    receiveFrom(r)
  }

  // Models `decide::taking` and `decide::replaceable`: a replica writes
  // what the home sends where its file still holds what it last took or
  // what it sent, and otherwise holds it back until its next round sends
  // the save. `replaceable` also names a save set aside earlier, which a
  // replica records only when a path blocks its write; the model has no
  // blocked paths, so it never records one.
  pure def writes(onDisk: int, s: Synced, sentContent: int, incoming: int): bool =
    onDisk == s.content or onDisk == sentContent or onDisk == incoming

  // A content no save writes stands for a file the request did not send.
  pure def sentOf(request: Request, f: File): int =
    if (request.changes.keys().contains(f)) request.changes.get(f).content else -1

  // The content and version an outcome gives a file, unless an update
  // gives a later one, as when the home applied a change sent again.
  pure def incomingFor(request: Request, answer: Answer, s: Synced, f: File): Synced = {
    val outcome = if (answer.outcomes.keys().contains(f))
      match answer.outcomes.get(f) {
        | SetAside(current) => current
        | Applied(v) => { content: request.changes.get(f).content, version: v }
      }
    else s
    if (answer.updates.keys().contains(f)
        and answer.updates.get(f).version > outcome.version) answer.updates.get(f)
    else outcome
  }

  pure def isSetAside(o: Outcome): bool = match o { | SetAside(_) => true | Applied(_) => false }

  // The home applied the content the replica sent, and no later update
  // came: the replica records it whatever it saved since.
  pure def recordsOnly(answer: Answer, f: File): bool =
    answer.outcomes.keys().contains(f) and match answer.outcomes.get(f) {
      | Applied(v) =>
        not(answer.updates.keys().contains(f) and answer.updates.get(f).version > v)
      | SetAside(_) => false
    }

  action applyAnswerOn(r: Machine): bool = {
    val request = round.get(r).request
    val answer = round.get(r).answer
    val d = disk.get(r)
    val s = synced.get(r)
    val setAside = answer.outcomes.keys().filter(f => isSetAside(answer.outcomes.get(f)))
    val lost = setAside.map(f => request.changes.get(f).content)
    val incoming = FILES.mapBy(f => incomingFor(request, answer, s.get(f), f))
    val named = FILES.filter(f =>
      answer.outcomes.keys().contains(f) or answer.updates.keys().contains(f))
    val recorded = named.filter(f => recordsOnly(answer, f))
    val written = named.exclude(recorded).filter(f =>
      writes(d.get(f), s.get(f), sentOf(request, f), incoming.get(f).content))
    val taking = recorded.union(written)
    val heldNow = named.exclude(taking)
    all {
      round.get(r).stage == Answered,
      round' = round.set(r, IDLE),
      kept' = kept.setBy(r, k => k.union(lost)),
      setAsideFiles' = setAsideFiles.setBy(r, files => files.union(setAside)),
      disk' = disk.set(r, FILES.mapBy(f =>
        if (written.contains(f)) incoming.get(f).content else d.get(f))),
      synced' = synced.set(r, FILES.mapBy(f =>
        if (taking.contains(f)) incoming.get(f) else s.get(f))),
      seen' = seen.set(r, answer.seq),
      heldBack' = heldBack.setBy(r, h => h.exclude(taking).union(heldNow)),
      overwritten' = overwritten.union(written
        .filter(f => d.get(f) != incoming.get(f).content).map(f => d.get(f))),
      wait' = if (wait.phase == SourceRound and wait.source == r) {
        ...wait,
        phase: if (wait.dest == HOME) Done else AwaitAck,
        target: answer.seq,
        conflict: lost.intersect(wait.saved) != Set(),
      } else wait,
    }
  }

  action applyAnswerAt(r: Machine): bool = all {
    applyAnswerOn(r),
    unchangedHome,
    homeOnline' = homeOnline,
    nextContent' = nextContent,
    readerSaves' = readerSaves,
  }

  action applyAnswer = {
    nondet r = REPLICAS.oneOf()
    applyAnswerAt(r)
  }

  // The link to the home drops, losing the round in flight either way.
  action dropRoundOf(r: Machine): bool = all {
    round.get(r).stage != Idle,
    round' = round.set(r, IDLE),
    unchangedReplicas,
    unchangedHome,
    homeOnline' = homeOnline,
    wait' = wait,
    nextContent' = nextContent,
    overwritten' = overwritten,
    readerSaves' = readerSaves,
  }

  action dropRound = {
    nondet r = REPLICAS.oneOf()
    dropRoundOf(r)
  }

  action homeGoes = all {
    homeOnline,
    homeOnline' = false,
    round' = round,
    unchangedReplicas,
    unchangedHome,
    wait' = wait,
    nextContent' = nextContent,
    overwritten' = overwritten,
    readerSaves' = readerSaves,
  }

  action homeReturns = all {
    not(homeOnline),
    homeOnline' = true,
    round' = round,
    unchangedReplicas,
    unchangedHome,
    wait' = wait,
    nextContent' = nextContent,
    overwritten' = overwritten,
    readerSaves' = readerSaves,
  }

  // A caller on `src` waits for its saves at `dst`. A replica runs a round
  // for it at once, which scans saves its watcher may not have reported.
  // The home orders its own saves at once.
  action startWaitAt(src: Machine, dst: Machine): bool = all {
    src != dst,
    wait.phase == NoWait or wait.phase == Done,
    if (src == HOME) {
      val scan = scanned(homeSeq, homeFiles, homeDisk)
      all {
        homeSeq' = scan._1,
        homeFiles' = scan._2,
        taken' = taken,
        history' = history.put(scan._1, versions(scan._2)),
        applied' = applied.union(FILES.map(f => homeDisk.get(f))),
        homeDisk' = homeDisk,
        savers' = savers,
        wait' = { ...NO_WAIT, phase: AwaitAck, source: src, dest: dst, target: scan._1 },
        round' = round,
        unchangedReplicas,
      }
    } else {
      val changed = changedOn(disk.get(src), synced.get(src))
      all {
        src != READER,
        scanOn(src),
        wait' = {
          ...NO_WAIT,
          phase: SourceRound,
          source: src,
          dest: dst,
          saved: changed.map(f => disk.get(src).get(f)),
        },
      }
    },
    homeOnline' = homeOnline,
    nextContent' = nextContent,
    overwritten' = overwritten,
    readerSaves' = readerSaves,
  }

  action startWait = {
    nondet src = MACHINES.oneOf()
    nondet dst = MACHINES.oneOf()
    startWaitAt(src, dst)
  }

  // Models `decide::not_applied`: the destination acknowledges once it
  // has taken the target, naming the files it held back from it.
  pure def notAppliedOn(held: Set[File], s: File -> Synced, target: int): Set[File] =
    held.filter(f => s.get(f).version < target)

  action ack = all {
    wait.phase == AwaitAck,
    wait.dest != HOME,
    seen.get(wait.dest) >= wait.target,
    wait' = { ...wait, phase: Acked, acked: notAppliedOn(heldBack.get(wait.dest),
      synced.get(wait.dest), wait.target) },
    round' = round,
    unchangedReplicas,
    unchangedHome,
    homeOnline' = homeOnline,
    nextContent' = nextContent,
    overwritten' = overwritten,
    readerSaves' = readerSaves,
  }

  // The acknowledgment arrives, or the link loses it and the caller asks
  // again.
  action ackArrives = {
    nondet lost = Set(true, false).oneOf()
    all {
      wait.phase == Acked,
      wait' = if (lost) { ...wait, phase: AwaitAck }
        else { ...wait, phase: Done, notApplied: wait.acked },
      round' = round,
      unchangedReplicas,
      unchangedHome,
      homeOnline' = homeOnline,
      nextContent' = nextContent,
      overwritten' = overwritten,
      readerSaves' = readerSaves,
    }
  }

  action step = any {
    save, homeScan, send, receive, applyAnswer, dropRound, homeGoes, homeReturns,
    startWait, ack, ackArrives,
  }

  val allKept = REPLICAS.fold(Set(), (acc, r) => acc.union(kept.get(r)))

  // Sync replaces only a content the home ordered or a replica kept aside:
  // what a file holds when sync replaces it, not what a scan saw.
  val noContentReplacedUnkept = overwritten.subseteq(applied.union(allKept))

  // A save is kept aside only when another machine saved that file too.
  val loneWriterKeepsEverySave = WRITERS.forall(r =>
    setAsideFiles.get(r).forall(f => savers.get(f).exclude(Set(r)) != Set()))

  val keptNeverApplied = allKept.intersect(applied) == Set()

  val readerNeverWrites = readerSaves.intersect(applied) == Set()

  // With nothing in flight and nothing unsent, every copy has the home's
  // files.
  val quiet = REPLICAS.forall(r => all {
    round.get(r).stage == Idle,
    seen.get(r) == homeSeq,
    heldBack.get(r) == Set(),
    changedOn(disk.get(r), synced.get(r)) == Set(),
  }) and FILES.forall(f => homeDisk.get(f) == homeFiles.get(f).content)

  val converged = quiet implies REPLICAS.forall(r =>
    synced.get(r) == homeFiles and disk.get(r) == homeDisk)

  // A finished wait counts only changes the destination applied, and
  // reports a save the home kept aside.
  val waitsAreHonest = wait.phase == Done implies all {
    wait.dest == HOME or FILES.forall(f =>
      wait.notApplied.contains(f)
        or synced.get(wait.dest).get(f).version >= history.get(wait.target).get(f)),
    (wait.source == HOME)
      or (wait.conflict == (wait.saved.intersect(kept.get(wait.source)) != Set())),
  }

  val invariants = all {
    noContentReplacedUnkept, loneWriterKeepsEverySave, keptNeverApplied, readerNeverWrites,
    converged, waitsAreHonest,
  }

  run replicaEditReachesEveryCopyTest =
    init.then(saveOn("r1", "a")).then(sendFrom("r1")).then(receiveFrom("r1"))
      .then(applyAnswerAt("r1")).then(sendFrom("r2")).then(receiveFrom("r2"))
      .then(applyAnswerAt("r2"))
      .expect(homeDisk.get("a") == 3 and disk.get("r2").get("a") == 3)

  run concurrentSavesKeepBothTest =
    init.then(saveOn("r1", "a")).then(saveOn("r2", "a"))
      .then(sendFrom("r1")).then(sendFrom("r2"))
      .then(receiveFrom("r1")).then(receiveFrom("r2"))
      .then(applyAnswerAt("r1")).then(applyAnswerAt("r2"))
      .expect(homeDisk.get("a") == 3 and kept.get("r2") == Set(4)
        and disk.get("r2").get("a") == 3)

  run homeSaveBeatsReplicaTest =
    init.then(saveOn(HOME, "b")).then(saveOn("r1", "b")).then(sendFrom("r1"))
      .then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .expect(homeDisk.get("b") == 3 and kept.get("r1") == Set(4))

  run readerRefusesSavesTest =
    init.then(saveOn(READER, "a")).then(sendFrom(READER))
      .expect(kept.get(READER) == Set(3) and disk.get(READER).get("a") == 1)

  run unsentSaveIsHeldBackTest =
    init.then(saveOn(HOME, "a")).then(homeScan).then(sendFrom("r1"))
      .then(receiveFrom("r1")).then(saveOn("r1", "a")).then(applyAnswerAt("r1"))
      .expect(heldBack.get("r1") == Set("a") and disk.get("r1").get("a") == 4)

  run waitAcrossReconnectTest =
    init.then(saveOn("r1", "a")).then(homeGoes).then(startWaitAt("r1", "r2"))
      .then(homeReturns).then(sendFrom("r1")).then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .then(sendFrom("r2")).then(receiveFrom("r2")).then(applyAnswerAt("r2"))
      .then(ack).then(ackArrives)
      .expect(wait.phase == Done or wait.phase == AwaitAck)

  run conflictingSaveIsReportedTest =
    init.then(saveOn(HOME, "a")).then(saveOn("r1", "a")).then(startWaitAt("r1", HOME))
      .then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .expect(wait.phase == Done and wait.conflict)

  run secondSaveDuringARoundAppliesTest =
    init.then(saveOn("r1", "a")).then(sendFrom("r1")).then(saveOn("r1", "a"))
      .then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .then(sendFrom("r1")).then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .expect(homeDisk.get("a") == 4 and kept.get("r1") == Set())

  run saveAfterALostAnswerAppliesTest =
    init.then(saveOn("r1", "a")).then(sendFrom("r1")).then(receiveFrom("r1"))
      .then(dropRoundOf("r1")).then(saveOn("r1", "a")).then(sendFrom("r1"))
      .then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .expect(homeDisk.get("a") == 4 and kept.get("r1") == Set())

  run homeSaveAfterItsScanStaysTest =
    init.then(saveOn("r1", "a")).then(sendFrom("r1")).then(homeScan).then(saveOn(HOME, "a"))
      .then(receiveFrom("r1")).then(applyAnswerAt("r1"))
      .expect(homeDisk.get("a") == 4 and kept.get("r1") == Set(3)
        and disk.get("r1").get("a") == 1)
}
