module presence {
  type PrepStage = AwaitingBlockers | SettingUp

  // The state a removal replaced, which a failed removal returns to
  // (`release_space`).
  type Prior = WasReady | WasFailed | WasAwaitingBlockers

  type Presence =
    | Absent
    | Preparing(PrepStage)
    | Ready
    | Failed
    // A lifecycle operation holds the worktree. It carries whether the
    // workspace was failed, the state the operation returns it to.
    | Busy(bool)
    | Removing(Prior)
    | Removed
    // A move to the named machine is recorded here.
    | Moving(str)
    | Restoring

  pure def isLive(p: Presence): bool = p != Absent and p != Removed
  pure def isMoving(p: Presence): bool = match p {
    | Moving(_) => true
    | _ => false
  }
  pure def isBusy(p: Presence): bool = match p {
    | Busy(_) => true
    | _ => false
  }
  pure def isRemoving(p: Presence): bool = match p {
    | Removing(_) => true
    | _ => false
  }
  pure def isPreparing(p: Presence): bool = match p {
    | Preparing(_) => true
    | _ => false
  }
  pure def canOpen(p: Presence): bool = p == Absent or p == Removed

  pure def priorOf(p: Presence): Prior =
    if (p == Failed) WasFailed else if (p == Preparing(AwaitingBlockers)) WasAwaitingBlockers else WasReady
  pure def restoredFrom(r: Prior): Presence = match r {
    | WasReady => Ready
    | WasFailed => Failed
    | WasAwaitingBlockers => Preparing(AwaitingBlockers)
  }

  // The state a failed removal returns `p` to, or `p` when no removal
  // holds it (`release_space`).
  pure def released(p: Presence): Presence = match p {
    | Removing(prior) => restoredFrom(prior)
    | _ => p
  }
}
