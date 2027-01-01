module updates {
  import membershipSteps.* from "../../shoal-hub/specs/membership"

  pure val OLD = 1
  pure val LATEST = 2
  pure val MAX_OPERATIONS = 2

  type Update = UpdateIdle | Staged | Holding

  type OperationHold = OperationsOpen | OperationsHeld | HoldLapsed

  var hub: int
  var running: int
  var installed: int
  var joined: bool
  var claim: Holder
  var join: Join
  var update: Update
  var operations: int
  var waiting: int
  var operationHold: OperationHold

  action init = all {
    hub' = OLD,
    running' = OLD,
    installed' = OLD,
    joined' = false,
    claim' = Free,
    join' = JoinIdle,
    update' = UpdateIdle,
    operations' = 0,
    waiting' = 0,
    operationHold' = OperationsOpen,
  }

  action keepOperations = all {
    operations' = operations, waiting' = waiting, operationHold' = operationHold,
  }

  // Models `latest_release::target`.
  val mayStage = update == UpdateIdle and not(joined) and installed == running
    and LATEST > running

  action check = all {
    mayStage,
    update' = Staged,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join,
    keepOperations,
  }

  // Models `Hub::hold_membership`.
  val mayHold = update == Staged and claim == Free

  action hold = all {
    mayHold,
    claim' = Held,
    update' = Holding,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    join' = join,
    keepOperations,
  }

  // Models `Manager::install_latest`.
  action install = all {
    update == Holding,
    installed' = if (not(joined) and installed == running) LATEST else installed,
    claim' = Free,
    update' = UpdateIdle,
    hub' = hub, running' = running, joined' = joined, join' = join,
    keepOperations,
  }

  action requestJoin = all {
    join == JoinIdle,
    not(joined),
    join' = WaitsForClaim,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, update' = update,
    keepOperations,
  }

  // Models `Hub::join_hub`, `joinable`.
  val mayClaimJoin = join == WaitsForClaim and claim == Free

  action claimJoin = all {
    mayClaimJoin,
    if (not(joinable(installed != running, joined))) all {
      join' = JoinIdle,
      claim' = Free,
    } else all {
      join' = WaitsForWelcome,
      claim' = Joining,
    },
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    update' = update,
    keepOperations,
  }

  action welcome = all {
    join == WaitsForWelcome,
    joined' = takes(running, hub),
    claim' = Free,
    join' = JoinIdle,
    hub' = hub, running' = running, installed' = installed, update' = update,
    keepOperations,
  }

  // Models `Hub::leave_hub`.
  action leave = all {
    joined,
    claim == Free,
    joined' = false,
    hub' = hub, running' = running, installed' = installed, claim' = claim,
    join' = join, update' = update,
    keepOperations,
  }

  action updateHub = all {
    hub < LATEST,
    hub' = LATEST,
    running' = running, installed' = installed, joined' = joined, claim' = claim,
    join' = join, update' = update,
    keepOperations,
  }

  // Models `Hub::follow_hub`.
  action follow = all {
    joined,
    not(takes(running, hub)),
    claim == Free,
    follows(hub, schema(running)),
    installed' = hub,
    hub' = hub, running' = running, joined' = joined, claim' = claim,
    join' = join, update' = update,
    keepOperations,
  }

  action startOperation = all {
    operations + waiting < MAX_OPERATIONS,
    if (operationHold == OperationsHeld) all {
      waiting' = waiting + 1,
      operations' = operations,
    } else all {
      operations' = operations + 1,
      waiting' = waiting,
    },
    operationHold' = operationHold,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join, update' = update,
  }

  action endOperation = all {
    operations > 0,
    operations' = operations - 1,
    waiting' = waiting, operationHold' = operationHold,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join, update' = update,
  }

  // Models `auto_update::Update::quiesce`.
  action holdOperations = all {
    installed != running,
    operationHold == OperationsOpen,
    operationHold' = OperationsHeld,
    operations' = operations, waiting' = waiting,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join, update' = update,
  }

  // Models `auto_update::Pending::release_hung`.
  action lapseHold = all {
    operationHold == OperationsHeld,
    operations == 0,
    operationHold' = HoldLapsed,
    operations' = waiting,
    waiting' = 0,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join, update' = update,
  }

  // Models `auto_update::Update::quiesce`.
  action restart = all {
    installed != running,
    operationHold != OperationsOpen,
    operations == 0,
    claim == Free,
    join == JoinIdle,
    running' = installed,
    update' = UpdateIdle,
    operations' = waiting,
    waiting' = 0,
    operationHold' = OperationsOpen,
    hub' = hub, installed' = installed, joined' = joined, claim' = claim,
    join' = join,
  }

  action step = any {
    check,
    hold,
    install,
    requestJoin,
    claimJoin,
    welcome,
    leave,
    updateHub,
    follow,
    startOperation,
    endOperation,
    holdOperations,
    lapseHold,
    restart,
  }

  val joinedNeverPastTheHub = joined implies (installed <= hub and running <= hub)

  val holdsOnlyForARestart = (operationHold != OperationsOpen implies installed != running)
    and (waiting > 0 implies operationHold == OperationsHeld)

  val invariants = joinedNeverPastTheHub and holdsOnlyForARestart

  run aMachineOnItsOwnRestartsOntoTheLatestTest =
    init
      .then(check)
      .then(hold)
      .then(install)
      .then(holdOperations)
      .then(restart)
      .expect(running == LATEST)

  run aJoinDuringTheDownloadLeavesTheReleaseUninstalledTest =
    init
      .then(check)
      .then(requestJoin)
      .then(claimJoin)
      .expect(not(mayHold))
      .then(welcome)
      .then(hold)
      .then(install)
      .expect(joined and installed == OLD)

  run aJoinWaitingOnTheUpdateIsRefusedTest =
    init
      .then(check)
      .then(hold)
      .then(requestJoin)
      .expect(not(mayClaimJoin))
      .then(install)
      .then(claimJoin)
      .expect(not(joined) and join == JoinIdle and installed == LATEST)

  run aJoinedMachineFollowsTheHubToTheLatestTest =
    init
      .then(requestJoin)
      .then(claimJoin)
      .then(welcome)
      .expect(not(mayStage))
      .then(updateHub)
      .then(follow)
      .then(holdOperations)
      .then(restart)
      .expect(joined and running == LATEST and invariants)

  run operationsThatKeepStartingNeverHoldTheRestartBackTest =
    init
      .then(check)
      .then(hold)
      .then(install)
      .then(startOperation)
      .then(holdOperations)
      .then(startOperation)
      .expect(operations == 1 and waiting == 1)
      .then(endOperation)
      .then(startOperation)
      .expect(operations == 0 and waiting == 2)
      .then(restart)
      .expect(running == LATEST and operations == 2 and operationHold == OperationsOpen)

  run aRunningOperationHoldsTheRestartBackTest =
    init
      .then(check)
      .then(hold)
      .then(install)
      .then(startOperation)
      .then(holdOperations)
      .then(restart)
      .fail()

  run aLapsedHoldStillRestartsTest =
    init
      .then(check)
      .then(hold)
      .then(install)
      .then(holdOperations)
      .then(startOperation)
      .then(lapseHold)
      .expect(operations == 1 and waiting == 0)
      .then(startOperation)
      .expect(operations == 2)
      .then(endOperation)
      .then(endOperation)
      .then(restart)
      .expect(running == LATEST and operationHold == OperationsOpen)
}
