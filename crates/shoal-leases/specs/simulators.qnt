// The actions model `sim.rs`, `sim/planning.rs`, `sim/records.rs`,
// `sim/audit.rs` and `sim/simctl.rs` in `crates/shoal-leases/src`.
module simulators {

  // Models `SimulatorState`.
  type Recorded = NoRecord | Idle | Booting | Leased | Failed

  type Holder = User | Agent

  type Device = { recorded: Recorded, owner: int, last: int, holder: Holder }

  // Models `CleanRequestStatus`.
  type Audit = NoAudit | Requested | Acquired | Busy | AuditFailed | Interrupted

  type Workspace = Ready | Removing | Unready | Removed

  type Step = Free | Claim | Create | Erase | Boot | Finish | Delete | Forget | ShutDown | Remove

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
    present: int -> bool,
    audits: int -> Audit,
    op: Op,
    claimedHeld: bool,
    erasedOthers: bool,
    erasedUnaudited: bool,
    usersLease: int -> bool,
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

  // Models `records::HELD`.
  pure def held(r: Recorded): bool = r == Booting or r == Leased or r == Failed

  def leaseOf(w: int): int =
    DEVICES.fold(0, (found, d) => if (st.devices.get(d).owner == w) d else found)

  // Models `records::list`.
  def ownedBy(d: int, w: int): bool = {
    val device = st.devices.get(d)
    device.recorded != NoRecord
      and (device.owner == w or (device.owner == 0 and device.last == w))
  }

  // Models `planning::plan`.
  def mayAllocate(d: int): bool = {
    val device = st.devices.get(d)
    device.recorded == NoRecord or (device.recorded == Idle and device.owner == 0 and st.present.get(d))
  }

  // Models `acquire_simulator`, `check_existing_request`, `check_existing_device`, `record_holder`, `Acquirer::renewed_by`.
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

  // Models `start_clean_request`, `records::begin`, `planning::plan`.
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

  action busy(w: int, clean: bool): bool = all {
    st.op.step == Free,
    st.workspaces.get(w) == Ready,
    leaseOf(w) == 0,
    DEVICES.forall(d => not(mayAllocate(d))),
    st' = { ...st, audits: if (clean) st.audits.set(w, Busy) else st.audits },
  }

  // Models `record_claim`.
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

  // Models `simctl::create`, `reconcile_sim`.
  action create = all {
    st.op.step == Create,
    st' = { ...st, present: st.present.set(st.op.device, true), op: { ...st.op, step: Boot } },
  }

  // Models `simctl::erase`, `record_clean_progress`.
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

  // Models `simctl::wait_for_boot`.
  action boot = all {
    st.op.step == Boot,
    st' = { ...st, op: { ...st.op, step: Finish, booted: true } },
  }

  action bootFails = all {
    st.op.step == Create or st.op.step == Erase or st.op.step == Boot,
    st' = { ...st, op: { ...st.op, step: Finish, booted: false } },
  }

  // Models `record_boot`, `finish_boot`, `finish_clean_request`.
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

  // Models `release_locked_simulator`, `record_released`.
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

  // Models `shutdown_sim`.
  action shutDown = all {
    st.op.step == ShutDown,
    st' = { ...st, op: free },
  }

  // Models `give_simulator_lease_to_user`.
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

  // Models `expire_simulators`.
  action expire(d: int): bool = all {
    st.op.step == Free,
    st.devices.get(d).recorded == Idle,
    st.devices.get(d).owner == 0,
    st' = { ...st, op: { ...free, step: Delete, device: d, purpose: ForExpiry } },
  }

  // Models `delete_sim`.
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

  action removalBegins(w: int): bool = all {
    st.workspaces.get(w) == Ready or st.workspaces.get(w) == Unready,
    st' = { ...st, workspaces: st.workspaces.set(w, Removing) },
  }

  // Models `remove_simulators`.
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

  action removalEnds = all {
    st.op.step == Remove,
    val w = st.op.workspace
    all {
      DEVICES.forall(d => not(ownedBy(d, w))),
      st' = { ...st, workspaces: st.workspaces.set(w, Removed), op: free },
    },
  }

  action callFails = all {
    st.op.step == Delete or st.op.step == ShutDown,
    val w = st.op.workspace
    st' = { ...st,
      workspaces: if (st.op.purpose == ForRemoval) st.workspaces.set(w, Unready) else st.workspaces,
      op: free,
    },
  }

  // Models `interrupt_clean_requests` in `shoal-daemon`.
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

  val devicesAreRecorded = DEVICES.forall(d => st.present.get(d) implies st.devices.get(d).recorded != NoRecord)

  val claimsTakeIdleDevices = not(st.claimedHeld)

  val cleanErasesItsOwnDevice = not(st.erasedOthers)

  val erasesAreAudited = not(st.erasedUnaudited)

  val auditsInProgressRun = WORKSPACES.forall(w =>
    st.audits.get(w) == Requested implies (st.op.step != Free and st.op.workspace == w))

  val removedHoldsNothing = WORKSPACES.forall(w =>
    st.workspaces.get(w) == Removed implies DEVICES.forall(d => not(ownedBy(d, w))))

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
