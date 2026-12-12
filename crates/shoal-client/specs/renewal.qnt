// The renewals of one device's tokens by the instances of an app that share
// it, such as a browser's tabs, as docs/design/gateway.md (The client side)
// describes them. Each instance renews under the keeper's exclusion: it
// loads what the keeper holds and takes it unless it spent that renewal
// token itself, then either keeps what another instance renewed or presents
// its renewal token to the gateway, and keeps what the gateway issued. A
// keeper may fail to keep, and an instance may restart, losing what it held.
//
// The gateway issues the next generation of the renewal token for the
// current one, and revokes the device for an earlier one.
module renewal {
  pure val INSTANCES = Set(1, 2)

  type Phase =
    | Idle
    // Holds the keeper's exclusion.
    | Locked
    // Loaded the keeper's tokens and took them, or kept its own.
    | Loaded
    // The gateway issued tokens the instance has not kept yet.
    | Issued

  // The renewal token the gateway takes next, by its generation.
  var current: int
  var revoked: bool
  // The generation the keeper holds.
  var stored: int
  // The generation each instance holds.
  var memory: int -> int
  // The generations each instance spent since it last kept its tokens.
  var spent: int -> Set[int]
  var phase: int -> Phase
  // The instance that holds the keeper's exclusion, if any.
  var holder: Set[int]
  // Ghost: an instance restarted while it held tokens the keeper lacked.
  var lost: bool
  // Ghost: an instance presented a spent token while another one held
  // tokens the keeper lacked, which only that one knew.
  var unknowable: bool

  action init = all {
    current' = 1,
    revoked' = false,
    stored' = 1,
    memory' = INSTANCES.mapBy(_ => 1),
    spent' = INSTANCES.mapBy(_ => Set()),
    phase' = INSTANCES.mapBy(_ => Idle),
    holder' = Set(),
    lost' = false,
    unknowable' = false,
  }

  action unchangedGateway = all { current' = current, revoked' = revoked }
  action unchangedGhosts = all { lost' = lost, unknowable' = unknowable }

  action lock(i: int): bool = all {
    phase.get(i) == Idle,
    holder == Set(),
    not(revoked),
    holder' = Set(i),
    phase' = phase.set(i, Locked),
    unchangedGateway, unchangedGhosts,
    stored' = stored, memory' = memory, spent' = spent,
  }

  // Take what the keeper holds unless this instance spent it.
  action load(i: int): bool = all {
    phase.get(i) == Locked,
    val taken = if (spent.get(i).contains(stored)) memory.get(i) else stored
    memory' = memory.set(i, taken),
    phase' = phase.set(i, Loaded),
    unchangedGateway, unchangedGhosts,
    stored' = stored, spent' = spent, holder' = holder,
  }

  action release(i: int, phases: int -> Phase): bool = all {
    phase' = phases.set(i, Idle),
    holder' = Set(),
  }

  // Another instance renewed, and its tokens serve.
  action adopt(i: int): bool = all {
    phase.get(i) == Loaded,
    release(i, phase),
    unchangedGateway, unchangedGhosts,
    stored' = stored, memory' = memory, spent' = spent,
  }

  // Whether another instance than `i` holds tokens the keeper lacks.
  def othersUnkept(i: int): bool =
    INSTANCES.exclude(Set(i)).exists(j => spent.get(j) != Set())

  action present(i: int): bool = all {
    phase.get(i) == Loaded,
    val presented = memory.get(i)
    if (presented == current) all {
      current' = current + 1,
      revoked' = false,
      memory' = memory.set(i, current + 1),
      spent' = spent.set(i, spent.get(i).union(Set(presented))),
      phase' = phase.set(i, Issued),
      holder' = holder,
      unchangedGhosts,
    } else all {
      current' = current,
      revoked' = true,
      memory' = memory,
      spent' = spent,
      release(i, phase),
      lost' = lost,
      unknowable' = (unknowable or othersUnkept(i)),
    },
    stored' = stored,
  }

  // The gateway could not be reached.
  action unreachable(i: int): bool = all {
    phase.get(i) == Loaded,
    release(i, phase),
    unchangedGateway, unchangedGhosts,
    stored' = stored, memory' = memory, spent' = spent,
  }

  action keep(i: int): bool = all {
    phase.get(i) == Issued,
    stored' = memory.get(i),
    spent' = spent.set(i, Set()),
    release(i, phase),
    unchangedGateway, unchangedGhosts,
    memory' = memory,
  }

  // The keeper failed: the instance keeps serving its tokens.
  action failToKeep(i: int): bool = all {
    phase.get(i) == Issued,
    release(i, phase),
    unchangedGateway, unchangedGhosts,
    stored' = stored, memory' = memory, spent' = spent,
  }

  // The instance restarts with what the keeper holds; the exclusion it held
  // goes with it.
  action restart(i: int): bool = all {
    memory' = memory.set(i, stored),
    spent' = spent.set(i, Set()),
    phase' = phase.set(i, Idle),
    holder' = holder.exclude(Set(i)),
    lost' = (lost or spent.get(i) != Set()),
    unknowable' = unknowable,
    unchangedGateway,
    stored' = stored,
  }

  action step = nondet i = INSTANCES.oneOf()
    any {
      lock(i),
      load(i),
      adopt(i),
      present(i),
      unreachable(i),
      keep(i),
      failToKeep(i),
      restart(i),
    }

  // At most one instance renews at a time.
  val exclusive = holder.size() <= 1

  // The device is revoked only for a spent token that its instance could
  // not know of: one an instance lost in a restart, or one another instance
  // could not keep.
  val revokedOnlyForUnknowableTokens = revoked implies (lost or unknowable)

  val invariants = all { exclusive, revokedOnlyForUnknowableTokens }

  // An instance whose keeper failed renews again with the tokens it holds,
  // not with the spent token the keeper still holds.
  run renewalAfterAFailedKeepTest = init
    .then(lock(1)).then(load(1)).then(present(1)).then(failToKeep(1))
    .then(lock(1)).then(load(1)).then(present(1)).then(keep(1))
    .expect(all { not(revoked), stored == 3, current == 3 })

  // An instance takes what another renewed and kept.
  run anotherInstancesRenewalTest = init
    .then(lock(1)).then(load(1)).then(present(1)).then(keep(1))
    .then(lock(2)).then(load(2)).then(present(2)).then(keep(2))
    .expect(all { not(revoked), memory.get(2) == 3 })
}
