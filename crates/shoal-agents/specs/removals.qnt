module removals {
  var present: bool
  var completed: bool
  var admitted: bool

  action init = all {
    present' = true,
    completed' = false,
    admitted' = false,
  }

  action finish = all {
    present, not(completed), not(admitted),
    present' = true, completed' = true, admitted' = false,
  }

  action commit = all {
    present, completed, not(admitted),
    present' = true, completed' = false, admitted' = false,
  }

  action remove = all {
    present, not(admitted),
    present' = false, completed' = completed, admitted' = false,
  }

  action restore = all {
    not(present), not(admitted),
    present' = true, completed' = false, admitted' = false,
  }

  action poll = all {
    not(admitted),
    present' = present, completed' = completed, admitted' = completed,
  }

  action step = any {
    finish, commit, remove, restore, poll,
    all { admitted, init },
  }

  val invariants = admitted implies completed

  run aNewCommitSurvivesRemovalTest =
    init.then(finish).then(commit).then(remove).then(poll)
      .expect(not(admitted))
      .then(restore).then(finish).then(poll).expect(admitted)

  run removalBeforeThePollTest =
    init.then(finish).then(remove).then(poll).expect(admitted)
}
