// A machine's automatic update to the latest release, its joins of a hub
// and its daemon's restart onto a replaced binary, holding new operations
// back for it, as docs/design/distribution.md (Automatic updates) and
// docs/design/hub.md (Versions) describe them. Each action names the code
// it models: the daemon's `latest_release.rs` and `auto_update.rs` in
// `crates/shoal-daemon/src/daemon`, and
// `join.rs` and `follow.rs` in `crates/shoal-hub/src/member`, whose states
// and decisions the membership spec models.
module updates {
  import membershipSteps.* from "../../shoal-hub/specs/membership"

  // Releases, oldest first: the one the machine and the hub start at, and
  // the latest.
  pure val OLD = 1
  pure val LATEST = 2
  // The most background operations, such as a removal or a worktree's
  // setup, that run at once.
  pure val MAX_OPERATIONS = 2

  // Where the daemon's automatic update stands.
  type Update = UpdateIdle | Staged | Holding

  // Whether the daemon holds new operations back for its restart onto the
  // replaced binary, or held them back until requests and background passes
  // alone ran so long that they may have hung.
  type OperationHold = OperationsOpen | OperationsHeld | HoldLapsed

  // The release the hub runs.
  var hub: int
  // The release the daemon runs, and the one its binary's path holds.
  var running: int
  var installed: int
  // Whether the machine joined the hub.
  var joined: bool
  var claim: Holder
  var join: Join
  var update: Update
  // The background operations the daemon runs, and those that a daemon
  // about to restart held back, whose clients send them again until the
  // next daemon takes them.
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

  // What the actions of updates, joins and the hub leave as it was.
  action keepOperations = all {
    operations' = operations, waiting' = waiting, operationHold' = operationHold,
  }

  // `latest_release::target`: a machine on its own whose binary is the one
  // it runs takes a newer latest release.
  val mayStage = update == UpdateIdle and not(joined) and installed == running
    and LATEST > running

  // The update stages the release, which takes no claim.
  action check = all {
    mayStage,
    update' = Staged,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join,
    keepOperations,
  }

  // `Hub::hold_membership`, once the release is staged.
  val mayHold = update == Staged and claim == Free

  action hold = all {
    mayHold,
    claim' = Held,
    update' = Holding,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    join' = join,
    keepOperations,
  }

  // `Manager::install_latest`: deciding again under the hold, then
  // replacing the binary when the machine still takes the latest release.
  action install = all {
    update == Holding,
    installed' = if (not(joined) and installed == running) LATEST else installed,
    claim' = Free,
    update' = UpdateIdle,
    hub' = hub, running' = running, joined' = joined, join' = join,
    keepOperations,
  }

  // `shoal network join` reaches the daemon.
  action requestJoin = all {
    join == JoinIdle,
    not(joined),
    join' = WaitsForClaim,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, update' = update,
    keepOperations,
  }

  // `Hub::join_hub` takes the claim, and `joinable` refuses a machine that
  // joined, or whose binary an update replaced.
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

  // The hub welcomes a machine that runs its release, and refuses another.
  action welcome = all {
    join == WaitsForWelcome,
    joined' = takes(running, hub),
    claim' = Free,
    join' = JoinIdle,
    hub' = hub, running' = running, installed' = installed, update' = update,
    keepOperations,
  }

  // `Hub::leave_hub`, under the claim it takes and releases.
  action leave = all {
    joined,
    claim == Free,
    joined' = false,
    hub' = hub, running' = running, installed' = installed, claim' = claim,
    join' = join, update' = update,
    keepOperations,
  }

  // `shoal update` on the hub or a machine joined to it: the hub installs
  // the latest release.
  action updateHub = all {
    hub < LATEST,
    hub' = LATEST,
    running' = running, installed' = installed, joined' = joined, claim' = claim,
    join' = join, update' = update,
    keepOperations,
  }

  // `Hub::follow_hub`: a joined machine the hub refuses installs the hub's
  // release under the membership's hold, unless that release cannot read
  // the state this one keeps.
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

  // A client asks for a background operation, such as `shoal rm`. While
  // the daemon holds new operations back, the client waits for the next
  // daemon.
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

  // `auto_update::Update::quiesce` finds the binary replaced and holds new
  // operations back from then on.
  action holdOperations = all {
    installed != running,
    operationHold == OperationsOpen,
    operationHold' = OperationsHeld,
    operations' = operations, waiting' = waiting,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join, update' = update,
  }

  // `auto_update::Pending::release_hung`: once requests and background
  // passes alone, which the spec leaves out, have run for five minutes,
  // they may have hung, and new operations start again until the restart.
  // The clients that waited send theirs again, and this daemon takes them.
  action lapseHold = all {
    operationHold == OperationsHeld,
    operations == 0,
    operationHold' = HoldLapsed,
    operations' = waiting,
    waiting' = 0,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, join' = join, update' = update,
  }

  // `auto_update::Update::quiesce`: the daemon restarts onto a replaced
  // binary once no operation, request or claim of its own runs, which drops
  // a staged release. It took the hold before its first attempt. The
  // operations it held back run on the next daemon.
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

  // A joined machine never takes a release past the hub's: a newer one
  // would migrate its state past what the hub's release reads.
  val joinedNeverPastTheHub = joined implies (installed <= hub and running <= hub)

  // Only a daemon that waits to restart onto a replaced binary holds
  // operations back, and an operation waits only while one does.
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

  // Operations that keep starting wait for the next daemon, so the restart
  // waits only for the one that ran when the binary was replaced.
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

  // The restart waits for an operation that ran when the binary was
  // replaced.
  run aRunningOperationHoldsTheRestartBackTest =
    init
      .then(check)
      .then(hold)
      .then(install)
      .then(startOperation)
      .then(holdOperations)
      .then(restart)
      .fail()

  // A hold that lapsed lets new operations run on this daemon, which then
  // restarts once none runs.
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
