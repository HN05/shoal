// A machine's automatic update to the latest release, its joins of a hub
// and its daemon's restart onto a replaced binary, as
// docs/design/distribution.md (Automatic updates) and docs/design/hub.md
// (Versions) describe them. Each action names the code it models: the
// daemon's `latest_release.rs` in `crates/shoal-daemon/src/daemon`, and
// `join.rs` and `follow.rs` in `crates/shoal-hub/src/member`, whose states
// and decisions the membership spec models.
module updates {
  import membershipSteps.* from "../../shoal-hub/specs/membership"

  // Releases, oldest first: the one the machine and the hub start at, and
  // the latest.
  pure val OLD = 1
  pure val LATEST = 2

  // Where the daemon's automatic update stands.
  type Update = UpdateIdle | Staged | Holding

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

  action init = all {
    hub' = OLD,
    running' = OLD,
    installed' = OLD,
    joined' = false,
    claim' = Free,
    join' = JoinIdle,
    update' = UpdateIdle,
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
  }

  // `Hub::hold_membership`, once the release is staged.
  val mayHold = update == Staged and claim == Free

  action hold = all {
    mayHold,
    claim' = Held,
    update' = Holding,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    join' = join,
  }

  // `Manager::install_latest`: deciding again under the hold, then
  // replacing the binary when the machine still takes the latest release.
  action install = all {
    update == Holding,
    installed' = if (not(joined) and installed == running) LATEST else installed,
    claim' = Free,
    update' = UpdateIdle,
    hub' = hub, running' = running, joined' = joined, join' = join,
  }

  // `shoal hub join` reaches the daemon.
  action requestJoin = all {
    join == JoinIdle,
    not(joined),
    join' = WaitsForClaim,
    hub' = hub, running' = running, installed' = installed, joined' = joined,
    claim' = claim, update' = update,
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
  }

  // The hub welcomes a machine that runs its release, and refuses another.
  action welcome = all {
    join == WaitsForWelcome,
    joined' = takes(running, hub),
    claim' = Free,
    join' = JoinIdle,
    hub' = hub, running' = running, installed' = installed, update' = update,
  }

  // `Hub::leave_hub`, under the claim it takes and releases.
  action leave = all {
    joined,
    claim == Free,
    joined' = false,
    hub' = hub, running' = running, installed' = installed, claim' = claim,
    join' = join, update' = update,
  }

  // `shoal hub update`: the hub installs the latest release.
  action updateHub = all {
    hub < LATEST,
    hub' = LATEST,
    running' = running, installed' = installed, joined' = joined, claim' = claim,
    join' = join, update' = update,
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
  }

  // `auto_update::Update::quiesce`: the daemon restarts onto a replaced
  // binary once no request or claim of its own runs, which drops a staged
  // release.
  action restart = all {
    installed != running,
    claim == Free,
    join == JoinIdle,
    running' = installed,
    update' = UpdateIdle,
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
    restart,
  }

  // A joined machine never takes a release past the hub's: a newer one
  // would migrate its state past what the hub's release reads.
  val joinedNeverPastTheHub = joined implies (installed <= hub and running <= hub)

  val invariants = joinedNeverPastTheHub

  run aMachineOnItsOwnRestartsOntoTheLatestTest =
    init
      .then(check)
      .then(hold)
      .then(install)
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
      .then(restart)
      .expect(joined and running == LATEST and invariants)
}
