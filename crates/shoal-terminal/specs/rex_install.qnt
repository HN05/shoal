module rex_install {
  pure val installers = Set(1, 2)
  type Phase = Idle | Downloaded | Checked | Extracted | Verified | ResourcesPublished
  type Binary = Missing | Wrong | Pinned
  type State = {
    phase: int -> Phase,
    copy: int -> Binary,
    resources: Binary,
    published: Binary,
  }
  var s: State

  action init = s' = {
    phase: installers.mapBy(_ => Idle),
    copy: installers.mapBy(_ => Missing),
    resources: Missing,
    published: Missing,
  }

  def move(i: int, p: Phase): State = { ...s, phase: s.phase.set(i, p) }

  action download(i) = all {
    s.phase.get(i) == Idle,
    s.published == Missing,
    s' = move(i, Downloaded),
  }

  action checkArchive(i) = all {
    s.phase.get(i) == Downloaded,
    s' = move(i, Checked),
  }

  action extract(i, binary) = all {
    s.phase.get(i) == Checked,
    s' = { ...move(i, Extracted), copy: s.copy.set(i, binary) },
  }

  action verify(i) = all {
    s.phase.get(i) == Extracted,
    s.copy.get(i) == Pinned,
    s' = move(i, Verified),
  }

  action publishResources(i) = all {
    s.phase.get(i) == Verified,
    s' = { ...move(i, ResourcesPublished), resources: s.copy.get(i) },
  }

  action publish(i) = all {
    s.phase.get(i) == ResourcesPublished,
    s' = { ...move(i, Idle), published: s.copy.get(i), copy: s.copy.set(i, Missing) },
  }

  action interrupt(i) = all {
    s.phase.get(i) != Idle,
    s' = { ...move(i, Idle), copy: s.copy.set(i, Missing) },
  }

  action step = {
    nondet i = installers.oneOf()
    nondet binary = Set(Pinned, Wrong).oneOf()
    any {
      download(i), checkArchive(i), extract(i, binary), verify(i), publishResources(i), publish(i), interrupt(i),
      all { s.phase.get(i) == Idle, s.published == Pinned, s' = s },
    }
  }

  val invariants = and {
    s.published != Wrong,
    s.published == Pinned implies s.resources == Pinned,
    installers.forall(i => s.phase.get(i) == Verified implies s.copy.get(i) == Pinned),
  }

  run interruptedExtractionRetriesInPrivateTest = init
    .then(download(1)).then(checkArchive(1)).then(extract(1, Wrong)).then(interrupt(1))
    .then(download(1)).then(checkArchive(1)).then(extract(1, Pinned))
    .then(verify(1)).then(publishResources(1)).then(publish(1))
    .then(all { assert(s.published == Pinned), s' = s })

  run interruptedBundleDoesNotPublishTheExecutableTest = init
    .then(download(1)).then(checkArchive(1)).then(extract(1, Pinned))
    .then(verify(1)).then(publishResources(1)).then(interrupt(1))
    .then(all { assert(s.published == Missing), s' = s })
    .then(download(2))

  run crashBeforeRenamePreservesConcurrentPublicationTest = init
    .then(download(1)).then(checkArchive(1)).then(extract(1, Pinned)).then(verify(1))
    .then(download(2)).then(checkArchive(2)).then(extract(2, Pinned)).then(verify(2))
    .then(publishResources(1)).then(publishResources(2)).then(publish(2)).then(interrupt(1))
    .then(all { assert(s.published == Pinned), s' = s })
}
