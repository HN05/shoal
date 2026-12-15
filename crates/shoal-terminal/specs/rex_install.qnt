module rex_install {
  pure val installers = Set(1, 2)
  type Phase = Idle | Locked | Staged | Attached | Copied | Detached | Extracted | Verified
    | SurvivingAttach | SurvivingDetach
  type Image = Empty | Backing | Mounted
  type Binary = Missing | Wrong | Pinned
  type State = {
    phase: int -> Phase,
    image: Image,
    copy: int -> Binary,
    published: Binary,
  }
  var s: State

  action init = s' = {
    phase: installers.mapBy(_ => Idle),
    image: Empty,
    copy: installers.mapBy(_ => Missing),
    published: Missing,
  }

  pure def holds(p: Phase): bool = Set(Locked, Staged, Attached, Copied, Detached,
    SurvivingAttach, SurvivingDetach).contains(p)
  val owners = installers.filter(i => holds(s.phase.get(i)))

  def move(i: int, p: Phase): State = { ...s, phase: s.phase.set(i, p) }

  action acquire(i) = all {
    s.phase.get(i) == Idle,
    owners.size() == 0,
    s' = move(i, Locked),
  }

  // Slot::clean may itself be interrupted between detach and unlink.
  action recover(i) = all {
    s.phase.get(i) == Locked,
    s.image != Empty,
    s' = { ...s, image: if (s.image == Mounted) Backing else Empty },
  }

  action stageImage(i) = all {
    s.phase.get(i) == Locked,
    s.image == Empty,
    s' = { ...move(i, Staged), image: Backing },
  }

  action attach(i) = all {
    s.phase.get(i) == Staged,
    s' = { ...move(i, Attached), image: Mounted },
  }

  action copyServer(i, binary) = all {
    s.phase.get(i) == Attached,
    s' = { ...move(i, Copied), copy: s.copy.set(i, binary) },
  }

  action detach(i) = all {
    s.phase.get(i) == Copied,
    s' = { ...move(i, Detached), image: Backing },
  }

  action release(i) = all {
    s.phase.get(i) == Detached,
    s' = { ...move(i, Extracted), image: Empty },
  }

  action verify(i) = all {
    s.phase.get(i) == Extracted,
    s.copy.get(i) == Pinned,
    s' = move(i, Verified),
  }

  action publish(i) = all {
    s.phase.get(i) == Verified,
    s' = { ...move(i, Idle), published: s.copy.get(i), copy: s.copy.set(i, Missing) },
  }

  action installerExitsDuringHelper(i) = all {
    or {
      Set(Staged, Copied).contains(s.phase.get(i)),
      s.phase.get(i) == Locked and s.image == Mounted,
    },
    s' = { ...move(i, if (s.phase.get(i) == Staged) SurvivingAttach else SurvivingDetach),
           copy: s.copy.set(i, Missing) },
  }

  action helperFinishes(i) = all {
    Set(SurvivingAttach, SurvivingDetach).contains(s.phase.get(i)),
    s' = { ...move(i, Idle), image: if (s.phase.get(i) == SurvivingAttach) Mounted else Backing },
  }

  action interrupt(i) = all {
    s.phase.get(i) != Idle,
    s' = { ...move(i, Idle), copy: s.copy.set(i, Missing) },
  }

  action step = {
    nondet i = installers.filter(j => s.phase.get(j) != Idle or owners.size() == 0).oneOf()
    nondet binary = Set(Pinned, Wrong).oneOf()
    any {
      acquire(i), recover(i), stageImage(i), attach(i), copyServer(i, binary),
      detach(i), release(i), verify(i), publish(i), interrupt(i),
      installerExitsDuringHelper(i), helperFinishes(i),
    }
  }

  val invariants = and {
    owners.size() <= 1,
    s.published != Wrong,
    installers.forall(i => and {
      Set(Attached, Copied, SurvivingDetach).contains(s.phase.get(i)) implies s.image == Mounted,
      Set(Staged, Detached, SurvivingAttach).contains(s.phase.get(i)) implies s.image == Backing,
      s.phase.get(i) == Verified implies s.copy.get(i) == Pinned,
    }),
  }

  run lateAttachBlocksRecoveryTest = init
    .then(acquire(1)).then(stageImage(1)).then(installerExitsDuringHelper(1))
    .then(acquire(2)).fail()

  run retryRecoversAfterHelpersExitTest = init
    .then(acquire(1)).then(stageImage(1)).then(installerExitsDuringHelper(1))
    .then(helperFinishes(1)).then(acquire(2)).then(installerExitsDuringHelper(2))
    .then(helperFinishes(2)).then(acquire(1)).then(recover(1))
    .then(all { assert(s.image == Empty), s' = s })

  run interruptedRecoveryTest = init
    .then(acquire(1)).then(stageImage(1)).then(attach(1)).then(interrupt(1))
    .then(acquire(2)).then(recover(2)).then(interrupt(2))
    .then(acquire(1)).then(recover(1)).then(stageImage(1)).then(attach(1))
    .then(copyServer(1, Pinned)).then(detach(1)).then(release(1))
    .then(verify(1)).then(publish(1))
    .then(all { assert(s.image == Empty and s.published == Pinned), s' = s })

  run interruptedAttachLeavesOnlyBackingFileTest = init
    .then(acquire(1)).then(stageImage(1)).then(interrupt(1))
    .then(acquire(2)).then(recover(2))
    .then(all { assert(s.image == Empty), s' = s })

  run failedDetachCannotPublishTest = init
    .then(acquire(1)).then(stageImage(1)).then(attach(1))
    .then(copyServer(1, Pinned)).then(interrupt(1))
    .then(acquire(2)).then(recover(2)).then(recover(2))
    .then(all { assert(s.image == Empty and s.published == Missing), s' = s })

  run liveMountExcludesCompetitorTest = init
    .then(acquire(1)).then(stageImage(1)).then(attach(1)).then(acquire(2)).fail()

  run crashBeforeRenamePreservesConcurrentPublicationTest = init
    .then(acquire(1)).then(stageImage(1)).then(attach(1))
    .then(copyServer(1, Pinned)).then(detach(1)).then(release(1)).then(verify(1))
    .then(acquire(2)).then(stageImage(2)).then(attach(2))
    .then(copyServer(2, Pinned)).then(detach(2)).then(release(2)).then(verify(2))
    .then(publish(2)).then(interrupt(1))
    .then(all { assert(s.published == Pinned), s' = s })
}
