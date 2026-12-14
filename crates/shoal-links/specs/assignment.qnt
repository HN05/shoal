// One space and item. The link writer and recovery poll both hold the
// space's item claim from the start of the read through queue_assignment.
module assignment {
  var linked: bool
  var pending: bool
  var reading: bool
  var expected: bool
  var queued: int

  action init = all {
    linked' = false, pending' = false, reading' = false,
    expected' = false, queued' = 0,
  }

  // Origin::record, including a repeated link.
  action assignItem(existing, started) = all {
    not(reading),
    linked' = true,
    pending' = (pending or (not(linked) and existing and started)),
    expected' = if (linked) expected else (existing and started),
    queued' = queued, reading' = false,
  }

  action read = all {
    pending, not(reading), reading' = true,
    linked' = linked, pending' = pending, expected' = expected, queued' = queued,
  }

  action restart = all {
    reading' = false,
    linked' = linked, pending' = pending, expected' = expected, queued' = queued,
  }

  action queue = all {
    reading, pending, reading' = false, pending' = false,
    linked' = linked, expected' = expected, queued' = queued + 1,
  }

  action unlink = all { not(reading), init }

  action step = any {
    assignItem(true, true), assignItem(false, true), assignItem(true, false),
    read, restart, queue, unlink,
  }

  val invariants = all {
    reading implies pending,
    pending implies linked,
    queued + (if (pending) 1 else 0) == (if (expected) 1 else 0),
  }

  run aRestartDuringTheReadKeepsOneDeliveryTest =
    init.then(assignItem(true, true)).then(read).then(restart)
      .then(assignItem(true, true)).then(read).then(queue).then(restart)
      .then(all { assert(queued == 1 and not(pending)), restart })
}
