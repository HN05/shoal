module journal {
  type Space = Live | Retained | Expired | Forgotten
  type Journal = { space: Space, deletion: int, batches: int, protected: bool }
  var kept: Journal
  var selected: int
  var lostProtectedHistory: bool

  action init = all {
    kept' = { space: Live, deletion: 0, batches: 2, protected: false },
    selected' = 0,
    lostProtectedHistory' = false,
  }

  action change(updated: Journal): bool = all {
    kept' = updated,
    selected' = selected,
    lostProtectedHistory' = lostProtectedHistory,
  }

  action remove = all {
    kept.space == Live,
    change({ ...kept, space: Retained, deletion: kept.deletion + 1 }),
  }

  action returnSpace = all {
    kept.space != Live,
    change({ ...kept, space: Live, batches: kept.batches + 1, protected: false }),
  }

  action elapsed = all {
    kept.space == Retained,
    change({ ...kept, space: Expired }),
  }

  action protect = all {
    kept.space == Expired,
    change({ ...kept, protected: not(kept.protected) }),
  }

  action selectExpired = all {
    kept.space == Expired,
    not(kept.protected),
    selected' = kept.deletion,
    kept' = kept,
    lostProtectedHistory' = lostProtectedHistory,
  }

  action restart = all {
    selected' = 0,
    kept' = kept,
    lostProtectedHistory' = lostProtectedHistory,
  }

  action write = {
    val valid = selected == kept.deletion and kept.space == Expired and not(kept.protected)
    val more = valid and kept.batches > 0
    all {
      selected != 0,
      kept' = if (more) { ...kept, batches: kept.batches - 1 }
              else if (valid) { ...kept, space: Forgotten }
              else kept,
      selected' = if (more) selected else 0,
      lostProtectedHistory' = (lostProtectedHistory or
        (more and (kept.space != Expired or kept.protected or kept.deletion != selected))),
    }
  }

  action step = any { remove, returnSpace, elapsed, protect, selectExpired, restart, write }

  val invariants = and {
    not(lostProtectedHistory),
    kept.space != Forgotten or kept.batches == 0,
    kept.space != Live or kept.batches > 0,
  }

  run restartTest = init.then(remove).then(elapsed).then(selectExpired).then(write)
    .then(restart).then(selectExpired).then(write).then(write)
    .expect(kept.space == Forgotten)

  run staleTest = init.then(remove).then(elapsed).then(selectExpired)
    .then(returnSpace).then(remove).then(elapsed).then(write)
    .expect(kept.batches == 3 and selected == 0)
}
