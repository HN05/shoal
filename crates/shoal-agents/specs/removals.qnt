module removals {
  var present: bool
  var completed: bool
  var transferring: bool
  var admitted: bool

  action init = all {
    transferring' = false, present' = true,
    completed' = false,
    admitted' = false,
  }

  action finish = all {
    present, not(completed), not(admitted),
    transferring' = false, present' = true, completed' = true, admitted' = false,
  }

  action commit = all {
    present, completed, not(admitted),
    transferring' = false, present' = true, completed' = false, admitted' = false,
  }

  action remove = all {
    present, not(admitted),
    transferring' = false, present' = false, completed' = completed, admitted' = false,
  }

  action restore = all {
    not(present), not(admitted), not(transferring),
    transferring' = false, present' = true, completed' = false, admitted' = false,
  }

  action claim = all {
    not(present), not(admitted), not(transferring),
    transferring' = true, present' = false, completed' = completed, admitted' = false,
  }

  action report = all {
    transferring,
    transferring' = false, present' = false, completed' = completed, admitted' = false,
  }

  action poll = all {
    not(admitted),
    transferring' = transferring, present' = present, completed' = completed,
    admitted' = and { completed, not(transferring) },
  }

  action step = any {
    finish, commit, remove, restore, claim, report, poll,
    all { admitted, init },
  }

  val invariants = admitted implies and { completed, not(transferring) }

  run aClaimWaitsForItsReportTest =
    init.then(finish).then(remove).then(claim).then(poll).expect(not(admitted))
      .then(report).then(poll).expect(admitted)

  run aNewCommitSurvivesRemovalTest =
    init.then(finish).then(commit).then(remove).then(poll)
      .expect(not(admitted))
      .then(restore).then(finish).then(poll).expect(admitted)

  run removalBeforeThePollTest =
    init.then(finish).then(remove).then(poll).expect(admitted)
}
