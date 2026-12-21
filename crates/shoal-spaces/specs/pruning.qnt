module pruning {
  type Phase = Idle | Scanning | Waiting | Checked | Deleting | Detached
  type Location = Original | Moved | Removed
  type State = {
    location: Location,
    phase: Phase,
    pinned: bool,
    exclusive: bool,
    present: Set[int],
    reachable: Set[int],
    writing: Set[int],
    candidates: Set[int],
  }
  var s: State

  action init = s' = {
    location: Original, phase: Idle, pinned: false, exclusive: false,
    present: Set(1, 2), reachable: Set(), writing: Set(), candidates: Set(),
  }

  action scan = all {
    s.phase == Idle, s.location != Removed,
    s' = { ...s, phase: Scanning, pinned: true,
           candidates: s.present.exclude(s.reachable) },
  }

  action scanEnds = all {
    s.phase == Scanning,
    s' = { ...s, phase: Waiting },
  }

  action beginWrite(id: int): bool = all {
    s.location != Removed, not(s.exclusive), s.present.contains(id),
    not(s.writing.contains(id)),
    s' = { ...s, writing: s.writing.union(Set(id)) },
  }

  action publish(id: int): bool = all {
    s.writing.contains(id),
    s' = { ...s, writing: s.writing.exclude(Set(id)),
           reachable: s.reachable.union(Set(id)) },
  }

  action recheck = all {
    s.phase == Waiting, s.writing == Set(),
    s' = { ...s, phase: Checked, exclusive: true,
           candidates: s.candidates.exclude(s.reachable) },
  }

  action spawnBlocking = all {
    s.phase == Checked,
    s' = { ...s, phase: Deleting },
  }

  action cancel = all {
    s.phase != Idle, s.phase != Detached,
    s' = if (s.phase == Deleting) { ...s, phase: Detached }
         else { ...s, phase: Idle, pinned: false, exclusive: false },
  }

  action applyDeletion = all {
    s.phase == Deleting or s.phase == Detached,
    s' = { ...s, phase: Idle, pinned: false, exclusive: false,
           present: s.present.exclude(s.candidates) },
  }

  action relocate(destination: Location): bool = all {
    not(s.pinned), s.writing == Set(), s.location != Removed,
    s' = { ...s, location: destination },
  }

  action step = {
    nondet id = Set(1, 2).oneOf()
    any {
      scan, scanEnds, beginWrite(id), publish(id), recheck, spawnBlocking,
      cancel, applyDeletion, relocate(Moved), relocate(Removed), s' = s,
    }
  }

  val invariants = and {
    s.reachable.subseteq(s.present),
    s.writing.subseteq(s.present),
    (s.phase != Idle) implies (s.pinned and s.location != Removed),
    Set(Checked, Deleting, Detached).contains(s.phase) implies
      (s.exclusive and s.writing == Set() and s.candidates.intersect(s.reachable) == Set()),
  }

  run writerDuringScanTest =
    init.then(scan).then(beginWrite(1)).then(scanEnds).then(publish(1))
      .then(recheck).then(spawnBlocking).then(cancel).then(applyDeletion)
      .then(all { assert(s.present == Set(1)), s' = s })

  run cancellationBeforeDispatchTest =
    init.then(scan).then(scanEnds).then(recheck).then(cancel).then(relocate(Moved))
      .then(all { assert(s.present == Set(1, 2)), assert(not(s.exclusive)), s' = s })
}
