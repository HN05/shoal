// Shoal's managed simulators and the audit of clean requests, as
// `crates/shoal-leases/src/sim.rs` and `sim/audit.rs` record them and run
// simctl, across daemon restarts, failed simctl calls, an agent's end,
// expiry and the removal of a workspace. Every operation holds the
// simulators' gate from its read to its last write, so the model runs one
// at a time; a restart frees the gate. docs/design/leases.md (Simulators)
// describes the devices.
module simulators {
  // ---- What the store records

  // A device's recorded state (`SimulatorState`), or no record.
  type Recorded = NoRecord | Idle | Booting | Leased | Failed

  // Who holds a lease: the user, or the workspace's agent, whose end
  // releases it.
  type Holder = User | Agent

  // A device's record: the workspace that holds it and the one that last
  // did (0 for none), with the holder.
  type Device = { recorded: Recorded, owner: int, last: int, holder: Holder }

  // The latest clean request of a workspace (`CleanRequestStatus`).
  type Audit = NoAudit | Requested | Acquired | Busy | AuditFailed | Interrupted

  // A workspace, as the removal path moves it. A removal that fails, or
  // that a restart cuts off, leaves it failed until a retry.
  type Workspace = Ready | Removing | Unready | Removed

  // ---- The operation that holds the gate

  // What the running operation does next. An allocation claims, creates,
  // erases and boots its device; a deletion runs simctl, then forgets the
  // record; a release may shut its idle device down; a removal deletes the
  // workspace's devices one after another.
  type Step = Free | Claim | Create | Erase | Boot | Finish | Delete | Forget | ShutDown | Remove

  // Why a deletion runs, which says what follows it.
  type Purpose = ForRelease | ForRemoval | ForExpiry

  type Op = {
    step: Step,
    workspace: int,
    device: int,
    holder: Holder,
    clean: bool,
    reused: bool,
    booted: bool,
    purpose: Purpose,
  }

  val WORKSPACES = Set(1, 2)
  val DEVICES = Set(1, 2)

  type State = {
    workspaces: int -> Workspace,
    devices: int -> Device,
    // simctl has the device Shoal created for the record.
    present: int -> bool,
    audits: int -> Audit,
    op: Op,
    // A claim took a device that was not idle.
    claimedHeld: bool,
    // An erase ran on a device its request had not claimed.
    erasedOthers: bool,
    // An erase ran without its request recorded in progress.
    erasedUnaudited: bool,
    // The user acquired the lease of each workspace, or took it over, since
    // the lease began.
    usersLease: int -> bool,
    // A release for an agent's end released a lease the user held.
    releasedUsers: bool,
  }

  var st: State

  val free: Op = {
    step: Free, workspace: 0, device: 0, holder: User, clean: false, reused: false,
    booted: false, purpose: ForRelease,
  }

  val noDevice: Device = { recorded: NoRecord, owner: 0, last: 0, holder: User }

  action init = st' = {
    workspaces: WORKSPACES.mapBy(_ => Ready),
    devices: DEVICES.mapBy(_ => noDevice),
    present: DEVICES.mapBy(_ => false),
    audits: WORKSPACES.mapBy(_ => NoAudit),
    op: free,
    claimedHeld: false,
    erasedOthers: false,
    erasedUnaudited: false,
    usersLease: WORKSPACES.mapBy(_ => false),
    releasedUsers: false,
  }

  // `records::HELD`: the states of a device a lease holds.
  pure def held(r: Recorded): bool = r == Booting or r == Leased or r == Failed

  // The device that holds the lease of workspace `w`, or 0.
  def leaseOf(w: int): int =
    DEVICES.fold(0, (found, d) => if (st.devices.get(d).owner == w) d else found)

  // `records::list` for an owner: the devices it holds or last held.
  def ownedBy(d: int, w: int): bool = {
    val device = st.devices.get(d)
    device.recorded != NoRecord
      and (device.owner == w or (device.owner == 0 and device.last == w))
  }

  // `planning::plan` without a clean request's costs: an idle device that
  // simctl still has, or a slot for a new one.
  def mayAllocate(d: int): bool = {
    val device = st.devices.get(d)
    device.recorded == NoRecord or (device.recorded == Idle and device.owner == 0 and st.present.get(d))
  }

  // ---- Allocating

  // `acquire_simulator` under the gate, when the workspace holds a lease:
  // `check_existing_request` refuses a clean request, and
  // `check_existing_device` a lease that is not leased, and the lease is
  // renewed (`record_holder` from leased). The user's acquisition makes
  // it the user's, and an agent's leaves it as it is (`renewed_by`).
  action renew(w: int, holder: Holder): bool = all {
    st.op.step == Free,
    st.workspaces.get(w) == Ready,
    val d = leaseOf(w)
    all {
      d != 0,
      st.devices.get(d).recorded == Leased,
      st' = { ...st,
        devices: st.devices.setBy(d, device => { ...device,
          holder: if (holder == User) User else device.holder,
        }),
        usersLease: st.usersLease.set(w, st.usersLease.get(w) or holder == User),
      },
    },
  }

  // Otherwise a clean request records its audit first
  // (`start_clean_request`, `records::begin`), retrying a busy one, and the
  // plan picks the device `d`. A plan's evictions are deletions as expiry
  // runs them, under the same gate.
  action allocate(w: int, holder: Holder, clean: bool, d: int): bool = all {
    st.op.step == Free,
    st.workspaces.get(w) == Ready,
    leaseOf(w) == 0,
    mayAllocate(d),
    st' = { ...st,
      audits: if (clean) st.audits.set(w, Requested) else st.audits,
      usersLease: st.usersLease.set(w, holder == User),
      op: { ...free,
        step: Claim, workspace: w, device: d, holder: holder, clean: clean,
        reused: st.devices.get(d).recorded == Idle,
      },
    },
  }

  // Or no device can be had, and a clean request ends busy.
  action busy(w: int, clean: bool): bool = all {
    st.op.step == Free,
    st.workspaces.get(w) == Ready,
    leaseOf(w) == 0,
    DEVICES.forall(d => not(mayAllocate(d))),
    st' = { ...st, audits: if (clean) st.audits.set(w, Busy) else st.audits },
  }

  // `record_claim`: the claim is recorded before any simctl call, a new
  // device inserted booting and a reused one moved from idle.
  action claim = all {
    st.op.step == Claim,
    val d = st.op.device
    val device = st.devices.get(d)
    val reset = st.op.clean and st.op.reused
    st' = { ...st,
      devices: st.devices.set(d, { ...device,
        recorded: Booting, owner: st.op.workspace, holder: st.op.holder,
      }),
      op: { ...st.op,
        step: if (not(st.present.get(d))) Create else if (reset) Erase else Boot,
      },
      claimedHeld: st.claimedHeld or held(device.recorded),
    },
  }

  // `simctl::create`. The record names the device `shoal-<id>`, which
  // `reconcile_sim` finds when a restart cut off recording its UDID.
  action create = all {
    st.op.step == Create,
    st' = { ...st, present: st.present.set(st.op.device, true), op: { ...st.op, step: Boot } },
  }

  // `simctl::erase` for a clean request, once its selection is recorded
  // (`record_clean_progress`).
  action erase = all {
    st.op.step == Erase,
    val device = st.devices.get(st.op.device)
    st' = { ...st,
      op: { ...st.op, step: Boot },
      erasedOthers: st.erasedOthers
        or not(device.recorded == Booting and device.owner == st.op.workspace),
      erasedUnaudited: st.erasedUnaudited or st.audits.get(st.op.workspace) != Requested,
    },
  }

  // `simctl::wait_for_boot`.
  action boot = all {
    st.op.step == Boot,
    st' = { ...st, op: { ...st.op, step: Finish, booted: true } },
  }

  // A simctl call of the boot fails: the claim stays, failed.
  action bootFails = all {
    st.op.step == Create or st.op.step == Erase or st.op.step == Boot,
    st' = { ...st, op: { ...st.op, step: Finish, booted: false } },
  }

  // `record_boot` with `finish_boot`, then `finish_clean_request`. A
  // removal that began meanwhile fails the boot and leaves the claim to the
  // removal.
  action finish = all {
    st.op.step == Finish,
    val w = st.op.workspace
    val leased = st.op.booted and st.workspaces.get(w) == Ready
    st' = { ...st,
      devices: st.devices.setBy(st.op.device, device => { ...device,
        recorded: if (leased) Leased else Failed, last: w,
      }),
      audits: if (st.op.clean) st.audits.set(w, if (leased) Acquired else AuditFailed)
        else st.audits,
      op: free,
    },
  }

  // ---- Releasing

  // `release_locked_simulator`: a release the user asks for, or one for
  // the agent's end that finds the agent still holding the lease. A leased
  // device goes idle (`record_released`), and a release for an asleep
  // agent shuts it down after; a booting or failed one is deleted.
  action release(w: int, forAgent: bool, shutDown: bool): bool = all {
    st.op.step == Free,
    st.workspaces.get(w) == Ready,
    val d = leaseOf(w)
    val device = st.devices.get(d)
    all {
      d != 0,
      not(forAgent) or device.holder == Agent,
      if (device.recorded == Leased) st' = { ...st,
        devices: st.devices.set(d, { recorded: Idle, owner: 0, last: w, holder: User }),
        op: if (shutDown) { ...free, step: ShutDown, device: d } else free,
        releasedUsers: st.releasedUsers or (forAgent and st.usersLease.get(w)),
      } else st' = { ...st,
        op: { ...free, step: Delete, workspace: w, device: d, purpose: ForRelease },
        releasedUsers: st.releasedUsers or (forAgent and st.usersLease.get(w)),
      },
    },
  }

  // `shutdown_sim` of a released device, which leaves its record idle.
  action shutDown = all {
    st.op.step == ShutDown,
    st' = { ...st, op: free },
  }

  // `give_simulator_lease_to_user`, or a demo taking an agent's lease over.
  action giveToUser(w: int): bool = all {
    st.op.step == Free,
    val d = leaseOf(w)
    all {
      d != 0,
      st' = { ...st,
        devices: st.devices.setBy(d, device => { ...device, holder: User }),
        usersLease: st.usersLease.set(w, true),
      },
    },
  }

  // ---- Deleting

  // `expire_simulators`: an idle device past its idle time.
  action expire(d: int): bool = all {
    st.op.step == Free,
    st.devices.get(d).recorded == Idle,
    st.devices.get(d).owner == 0,
    st' = { ...st, op: { ...free, step: Delete, device: d, purpose: ForExpiry } },
  }

  // `delete_sim`: simctl shuts the device down and deletes it, then the
  // record goes.
  action deleteDevice = all {
    st.op.step == Delete,
    st' = { ...st, present: st.present.set(st.op.device, false), op: { ...st.op, step: Forget } },
  }

  action forget = all {
    st.op.step == Forget,
    st' = { ...st,
      devices: st.devices.set(st.op.device, noDevice),
      op: if (st.op.purpose == ForRemoval) { ...free, step: Remove, workspace: st.op.workspace }
        else free,
    },
  }

  // ---- Removing a workspace

  // The removal path moves the workspace out of ready before it takes the
  // gate, so an allocation that waits for the gate then refuses it.
  action removalBegins(w: int): bool = all {
    st.workspaces.get(w) == Ready or st.workspaces.get(w) == Unready,
    st' = { ...st, workspaces: st.workspaces.set(w, Removing) },
  }

  // `remove_simulators` takes the gate and deletes each device the
  // workspace holds or last held.
  action removeSimulators(w: int): bool = all {
    st.op.step == Free,
    st.workspaces.get(w) == Removing,
    st' = { ...st, op: { ...free, step: Remove, workspace: w } },
  }

  action removeDevice = all {
    st.op.step == Remove,
    val w = st.op.workspace
    val owned = DEVICES.filter(d => ownedBy(d, w))
    all {
      owned != Set(),
      nondet d = owned.oneOf()
      st' = { ...st, op: { ...st.op, step: Delete, device: d, purpose: ForRemoval } },
    },
  }

  // `remove_simulators` returns, and the rest of the removal runs.
  action removalEnds = all {
    st.op.step == Remove,
    val w = st.op.workspace
    all {
      DEVICES.forall(d => not(ownedBy(d, w))),
      st' = { ...st, workspaces: st.workspaces.set(w, Removed), op: free },
    },
  }

  // ---- What happens around it

  // A simctl call of a deletion or shutdown fails, and its operation
  // returns the error with the record unchanged. A removal then fails.
  action callFails = all {
    st.op.step == Delete or st.op.step == ShutDown,
    val w = st.op.workspace
    st' = { ...st,
      workspaces: if (st.op.purpose == ForRemoval) st.workspaces.set(w, Unready) else st.workspaces,
      op: free,
    },
  }

  // The daemon stops and starts again: the gate is free, and quarantine
  // marks clean requests in progress interrupted (`interrupt_clean_requests`)
  // and fails a removal it cut off.
  action daemonRestarts = all {
    st' = { ...st,
      op: free,
      audits: WORKSPACES.mapBy(w => if (st.audits.get(w) == Requested) Interrupted else st.audits.get(w)),
      workspaces: WORKSPACES.mapBy(w => if (st.workspaces.get(w) == Removing) Unready else st.workspaces.get(w)),
    },
  }

  action step = any {
    nondet w = WORKSPACES.oneOf()
    nondet d = DEVICES.oneOf()
    nondet holder = Set(User, Agent).oneOf()
    nondet flag = Set(true, false).oneOf()
    nondet other = Set(true, false).oneOf()
    any {
      renew(w, holder),
      allocate(w, holder, flag, d),
      busy(w, flag),
      release(w, flag, other),
      giveToUser(w),
      expire(d),
      removalBegins(w),
      removeSimulators(w),
    },
    claim,
    create,
    erase,
    boot,
    bootFails,
    finish,
    shutDown,
    deleteDevice,
    forget,
    removeDevice,
    removalEnds,
    callFails,
    daemonRestarts,
  }

  // ---- Invariants

  // A claim is recorded before simctl creates a device, and a device goes
  // before its record, so every device Shoal created stays owned.
  val devicesAreRecorded = DEVICES.forall(d => st.present.get(d) implies st.devices.get(d).recorded != NoRecord)

  // An allocation takes only an idle device, never one a lease holds.
  val claimsTakeIdleDevices = not(st.claimedHeld)

  // A clean request erases only the device it claimed, never one another
  // lease holds.
  val cleanErasesItsOwnDevice = not(st.erasedOthers)

  // An erase runs only while its request is recorded in progress, so even
  // an interrupted erase leaves an audit record.
  val erasesAreAudited = not(st.erasedUnaudited)

  // A clean request stays in progress only while its allocation runs.
  val auditsInProgressRun = WORKSPACES.forall(w =>
    st.audits.get(w) == Requested implies (st.op.step != Free and st.op.workspace == w))

  // A removed workspace holds no device, recorded or in simctl.
  val removedHoldsNothing = WORKSPACES.forall(w =>
    st.workspaces.get(w) == Removed implies DEVICES.forall(d => not(ownedBy(d, w))))

  // A release for an agent's end leaves a lease the user took over.
  val agentReleaseSparesTheUser = not(st.releasedUsers)

  val invariants = and {
    devicesAreRecorded,
    claimsTakeIdleDevices,
    cleanErasesItsOwnDevice,
    erasesAreAudited,
    auditsInProgressRun,
    removedHoldsNothing,
    agentReleaseSparesTheUser,
  }

  // ---- Scenarios

  // An agent's acquisition of a lease the user took over leaves it the
  // user's, so the agent's end does not release it.
  run anAgentRenewalKeepsTheUsersLeaseTest =
    init
      .then(allocate(1, Agent, false, 1))
      .then(claim)
      .then(create)
      .then(boot)
      .then(finish)
      .then(giveToUser(1))
      .then(renew(1, Agent))
      .expect(st.devices.get(1).holder == User and invariants)

  // A removal that begins while a device boots fails the boot and deletes
  // the claim once the allocation lets the gate go.
  run aRemovalDuringABootDeletesTheClaimTest =
    init
      .then(allocate(1, Agent, false, 1))
      .then(claim)
      .then(create)
      .then(removalBegins(1))
      .then(boot)
      .then(finish)
      .expect(st.devices.get(1).recorded == Failed)
      .then(removeSimulators(1))
      .then(removeDevice)
      .then(deleteDevice)
      .then(forget)
      .then(removalEnds)
      .expect(st.workspaces.get(1) == Removed and invariants)

  // A restart during a clean request's erase leaves the request
  // interrupted and the device claimed, which a release then deletes.
  run anEraseCutOffByARestartStaysAuditedTest =
    init
      .then(allocate(1, User, false, 1))
      .then(claim)
      .then(create)
      .then(boot)
      .then(finish)
      .then(release(1, false, false))
      .then(allocate(2, User, true, 1))
      .then(claim)
      .then(erase)
      .then(daemonRestarts)
      .expect(st.audits.get(2) == Interrupted and leaseOf(2) != 0
        and st.devices.get(leaseOf(2)).recorded == Booting)
      .then(release(2, false, false))
      .then(deleteDevice)
      .then(forget)
      .expect(leaseOf(2) == 0 and invariants)
}
