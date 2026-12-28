
// Models `conversions::steps`, `conversions::decide`.
module conversionSteps {
  // Models `ToWorkspaceState`, whose `Restarting` is `RestartingThere` here.
  type WorkspaceStep =
    | Creating
    | Preparing
    | Prepared
    | HandingOver
    | Undoing
    | Repairing
    | RestartingThere

  // Models `HandoffState`.
  type HandoffStep = Waiting | HandingOff | Restarting

  type Step =
    | NoConversion
    | ToWorkspace(WorkspaceStep)
    | ToChat(HandoffStep)
    | ToAgent(HandoffStep)
    | ToDirectory(HandoffStep)

  // Models `Step::restarts`.
  pure def restarting(s: Step): bool =
    s == ToWorkspace(RestartingThere) or s == ToChat(Restarting) or s == ToAgent(Restarting)
      or s == ToDirectory(Restarting)

  type Pending = { preparation: int, hookFailed: bool, held: bool }

  pure val NO_PENDING: Pending = { preparation: 0, hookFailed: false, held: false }

  // Models `Event::PreparationEnded`.
  type Ending = { operation: int, hookFails: bool }

  type Event =
    | PreparationStarted(int)
    | PreparationEnded(Ending)
    | Held
    | Proceed
    | WorktreeFailed
    | Cancel
    | UndoFailed
    | PreparationRetried
    | HandedOver(bool)
    | WorkspaceReplaced(bool)

  type Next = Stay | MoveTo(Step) | Finish

  type Effect = NoEffect | HandOver | GiveChatBack | Restart

  type Decision = { next: Next, pending: Pending, effect: Effect }

  pure def stays(p: Pending): Decision = { next: Stay, pending: p, effect: NoEffect }

  pure def finishes(p: Pending): Decision = { next: Finish, pending: p, effect: NoEffect }

  // Models `to_workspace`.
  pure def toWorkspace(w: WorkspaceStep, p: Pending, e: Event): Decision = {
    pure def moved(target: WorkspaceStep, effect: Effect): Decision =
      { next: MoveTo(ToWorkspace(target)), pending: p, effect: effect }
    match e {
      | PreparationStarted(operation) =>
        if (w == Creating)
          { next: MoveTo(ToWorkspace(Preparing)), pending: { ...p, preparation: operation }, effect: NoEffect }
        else stays(p)
      | PreparationEnded(ending) =>
        if (Set(Creating, Preparing, Prepared, HandingOver).contains(w)
            and (p.preparation == 0 or p.preparation == ending.operation))
          {
            next: if (w == HandingOver) Stay else MoveTo(ToWorkspace(Prepared)),
            pending: { ...p, preparation: ending.operation, hookFailed: ending.hookFails },
            effect: NoEffect,
          }
        else stays(p)
      | WorktreeFailed => if (w == Creating) moved(Undoing, GiveChatBack) else stays(p)
      | Proceed =>
        if (w == Undoing) moved(Undoing, GiveChatBack)
        else if (w == RestartingThere) moved(RestartingThere, Restart)
        else moved(HandingOver, HandOver)
      | HandedOver(restarts) =>
        if (w != HandingOver) stays(p)
        else if (restarts and (not(p.held) or p.hookFailed)) moved(RestartingThere, Restart)
        else finishes(p)
      | UndoFailed => if (w == Undoing) moved(Repairing, NoEffect) else stays(p)
      | PreparationRetried => if (w == Undoing) moved(Repairing, NoEffect) else stays(p)
      | Held => { next: Stay, pending: { ...p, held: true }, effect: NoEffect }
      | _ => stays(p)
    }
  }

  pure def afterTurn(
    h: HandoffStep, p: Pending, e: Event, moved: HandoffStep => Step
  ): Decision =
    match e {
      | Held => { next: Stay, pending: { ...p, held: true }, effect: NoEffect }
      | Proceed =>
        if (h == Restarting) { next: MoveTo(moved(Restarting)), pending: p, effect: Restart }
        else { next: MoveTo(moved(HandingOff)), pending: p, effect: HandOver }
      | Cancel => if (h == Waiting) finishes(p) else stays(p)
      | _ => stays(p)
    }

  // Models `handed_off`.
  pure def handedOff(h: HandoffStep, p: Pending, e: Event, moved: HandoffStep => Step): Decision =
    match e {
      | HandedOver(restarts) =>
        if (h == Restarting) stays(p)
        else if (restarts and not(p.held))
          { next: MoveTo(moved(Restarting)), pending: p, effect: Restart }
        else finishes(p)
      | _ => afterTurn(h, p, e, moved)
    }

  pure def decide(s: Step, p: Pending, e: Event): Decision = match s {
    | NoConversion => stays(p)
    | ToWorkspace(w) => toWorkspace(w, p, e)
    | ToChat(h) => match e {
      | WorkspaceReplaced(restoreQueued) =>
        if (h == HandingOff) {
          next: MoveTo(ToChat(Restarting)),
          pending: { ...p, held: p.held and not(restoreQueued) },
          effect: Restart,
        } else stays(p)
      | _ => afterTurn(h, p, e, x => ToChat(x))
    }
    | ToAgent(h) => handedOff(h, p, e, x => ToAgent(x))
    | ToDirectory(h) => handedOff(h, p, e, x => ToDirectory(x))
  }

  // Models `pending::apply`.
  pure def nextStep(s: Step, d: Decision): Step = match d.next {
    | Stay => s
    | MoveTo(target) => target
    | Finish => NoConversion
  }

  pure def nextPending(s: Step, d: Decision): Pending =
    if (nextStep(s, d) == NoConversion) NO_PENDING else d.pending

  // Models `pending::begin_step`.
  pure def begins(s: Step, p: Pending, e: Event, expected: Effect): bool = {
    val d = decide(s, p, e)
    match d.next {
      | MoveTo(_) => d.effect == expected
      | _ => false
    }
  }

  // Models `give_back`.
  pure def givesBack(s: Step): bool = s == ToWorkspace(Undoing)
}

module conversions {
  import conversionSteps.*
  import presence as P from "../../shoal-protocol/specs/presence"

  // Models `record::replace_chat`, `record::restore_chat`,
  // `record::replace_workspace`.
  type Kind = Chat | Workspace

  type Place = Checkout | Worktree

  type Run = Working | Idle | Stopped | Queued | Away

  type Why = NotStopped | UserStop | HookFailed | Told | ConversionStop | MoveStop

  // Models `OperationStep`.
  type Holder = Free | ConversionStep | MoveWorker

  // Models `Follows`.
  type After = RestartAgent | TellHook | KeepStopped

  // What the holder of the space's `ClaimKind::AgentHandover` does.
  // `HandOverTask(false)` is a stop's, which restarts nothing.
  type Task =
    | NoTask
    | Undo
    | HandOverTask(bool)
    | HandOffTask
    | SwitchTask
    | DirectoryTask
    | Forgetting

  pure def handsOver(t: Task): bool = match t { | HandOverTask(_) => true | _ => false }

  pure def restartsAfter(t: Task): bool = match t { | HandOverTask(restarts) => restarts | _ => true }

  type State = {
    kind: Kind,
    presence: P::Presence,
    worktree: bool,
    moving: bool,
    step: Step,
    pending: Pending,
    claim: Holder,
    task: Task,
    // Models `ClaimKind::Creation`.
    creating: bool,
    // Models `Spaces::opening_worktrees`.
    opening: bool,
    // `undo_failed_worktree` waits for the hand-over.
    undoing: bool,
    // `begin_converting_stop` recorded the stop, which waits for the creation
    // and the hand-over.
    stopping: bool,
    // The recorded preparation of the space itself, 0 without one.
    preparing: int,
    operations: int,
    agent: Run,
    place: Place,
    why: Why,
    // Models `LastSession::converted`, `save_taking`.
    forked: bool,
    userStopped: bool,
    // Whether the space works in a directory other than the one its agent
    // started in.
    startedElsewhere: bool,
  }

  var s: State

  pure val WORKING_CHAT: State = {
    kind: Chat, presence: P::Ready, worktree: false, moving: false,
    step: NoConversion, pending: NO_PENDING, claim: Free, task: NoTask,
    creating: false, opening: false, undoing: false, stopping: false,
    preparing: 0, operations: 0,
    agent: Working, place: Checkout, why: NotStopped, forked: false, userStopped: false,
    startedElsewhere: false,
  }

  action init = all { s' = WORKING_CHAT }

  // Models `pending::change`.
  def decided(e: Event): State = {
    val d = decide(s.step, s.pending, e)
    { ...s, step: nextStep(s.step, d), pending: nextPending(s.step, d) }
  }

  def agentRuns: bool = s.agent == Working or s.agent == Idle

  // Models `turn_ended`.
  def turnEnded: bool = s.agent != Working

  // Models `follows`, `pending::restarts`.
  def follows: After =
    if (s.pending.hookFailed) TellHook else if (s.pending.held) KeepStopped else RestartAgent

  // Models `convert_to_workspace`, `create_converted`. The creation claims no
  // hand-over: nothing hands the agent over before the worktree is ready.
  action convertsToWorkspace = all {
    s.kind == Chat,
    s.presence == P::Ready,
    s.step == NoConversion,
    s.task == NoTask,
    agentRuns,
    s' = { ...s,
      kind: Workspace, presence: P::Preparing(P::SettingUp), worktree: false,
      step: ToWorkspace(Creating), pending: NO_PENDING, creating: true, opening: true,
    },
  }

  def preparationStarts: State = {
    val operation = s.operations + 1
    { ...decided(PreparationStarted(operation)), preparing: operation, operations: operation }
  }

  // Models `finish_materialization`. A worktree that needs no setup is ready
  // at once, though its post-setup hook is still to run. A retry makes its
  // worktree within the preparation it recorded.
  action creationMakesWorktree(needsSetup: bool): bool = all {
    s.creating,
    P::isPreparing(s.presence),
    val made = if (s.opening) s else preparationStarts
    s' = { ...made,
      worktree: true, creating: false,
      presence: if (needsSetup) s.presence else P::Ready,
    },
  }

  // Models `begin_recorded`, `record_preparation`.
  action preparationRecorded = all {
    s.opening,
    not(s.creating),
    not(s.moving),
    s.kind == Workspace,
    P::isPreparing(s.presence) or s.presence == P::Ready,
    s' = { ...preparationStarts, opening: false },
  }

  // Models an error of `begin_recorded`, which ends the request.
  action openingFails = all {
    s.opening,
    not(s.creating),
    s' = { ...s, opening: false },
  }

  // Models `fail_creation`, which may leave part of the worktree.
  action creationFails(leaves: bool): bool = all {
    s.creating,
    P::isPreparing(s.presence) or s.presence == P::Failed,
    val failed = decided(WorktreeFailed)
    s' = { ...failed,
      presence: P::Failed, worktree: leaves, creating: false, opening: false, undoing: true,
    },
  }

  // Models `undo_failed_worktree`, `begin_step`.
  action undoBegins = all {
    s.undoing,
    s.task == NoTask,
    if (s.claim == Free and begins(s.step, s.pending, Proceed, GiveChatBack))
      s' = { ...decided(Proceed), undoing: false, claim: ConversionStep, task: Undo }
    else
      s' = { ...s, undoing: false },
  }

  // Models `hold_given_back`.
  action giveBackHolds = all {
    s.task == Undo,
    s.claim == ConversionStep,
    if (not(givesBack(s.step)))
      s' = { ...s, task: NoTask, claim: Free }
    else if (P::isPreparing(s.presence) or s.presence == P::Failed)
      s' = { ...s, presence: P::Removing(P::priorOf(s.presence)) }
    else
      s' = undoFailed,
  }

  // Models `remove_converted_worktree`.
  action giveBackRemovesWorktree = all {
    s.task == Undo,
    s.claim == ConversionStep,
    P::isRemoving(s.presence),
    s.worktree,
    s' = { ...s, worktree: false },
  }

  // Models `restore_chat`.
  action giveBackRestoresChat = all {
    s.task == Undo,
    s.claim == ConversionStep,
    P::isRemoving(s.presence),
    not(s.worktree),
    s' = { ...s,
      kind: Chat, presence: P::Ready, step: NoConversion, pending: NO_PENDING,
      task: NoTask, claim: Free,
    },
  }

  // Models `keep_failed_workspace`.
  def undoFailed: State = {
    { ...decided(UndoFailed), presence: P::released(s.presence), task: NoTask, claim: Free }
  }

  action giveBackFails = all {
    s.task == Undo,
    s.claim == ConversionStep,
    givesBack(s.step),
    s' = undoFailed,
  }

  // Models `prepare`, `fail_setup`: the worktree is set up, with its
  // post-setup hook still to run, or its setup failed.
  action setupEnds(fails: bool): bool = all {
    s.preparing != 0,
    s.presence == P::Preparing(P::SettingUp),
    not(s.creating),
    s' = { ...s, presence: if (fails) P::Failed else P::Ready },
  }

  // Models `operation::apply`, `tell_conversion`: the conversion learns the
  // end in the write that removes the preparation's record.
  action preparationEnds(hookFails: bool): bool = all {
    s.preparing != 0,
    not(P::isPreparing(s.presence)),
    val ending = { operation: s.preparing, hookFails: hookFails and s.presence == P::Ready }
    s' = { ...decided(PreparationEnded(ending)), preparing: 0 },
  }

  // Models `claim_pending_worktree`, `lifecycle::move_to`.
  action setupRetried = all {
    s.kind == Workspace,
    s.presence == P::Failed or P::isPreparing(s.presence),
    s.preparing == 0,
    not(s.creating),
    // The request takes a retry's preparation for its own.
    not(s.opening),
    val operation = s.operations + 1
    val retried = { ...decided(PreparationRetried),
      presence: P::Preparing(P::SettingUp), operations: operation,
    }
    if (s.worktree) s' = { ...retried, preparing: operation }
    else s' = { ...retried, creating: true },
  }

  // Models `waits`, `step_due`.
  def due: Effect = if (restarting(s.step)) Restart else match s.step {
    | NoConversion => NoEffect
    | ToWorkspace(w) =>
      if (w == Undoing) GiveChatBack
      else if (s.presence == P::Ready and not(s.opening) and s.preparing == 0 and turnEnded) HandOver
      else NoEffect
    | ToChat(_) => if (turnEnded) HandOver else NoEffect
    | ToAgent(_) => if (turnEnded) HandOver else NoEffect
    | ToDirectory(_) => if (turnEnded) HandOver else NoEffect
  }

  def relocationTask(begun: State): Task = match begun.step {
    | ToWorkspace(w) => if (w == Undoing) Undo else HandOverTask(true)
    | ToChat(_) => HandOffTask
    | ToAgent(_) => SwitchTask
    | ToDirectory(_) => DirectoryTask
    | NoConversion => NoTask
  }

  // Models `relocate`.
  action relocationBegins = all {
    s.task == NoTask,
    s.claim == Free,
    s.step != NoConversion,
    due != NoEffect,
    begins(s.step, s.pending, Proceed, due),
    val begun = decided(Proceed)
    s' = { ...begun, claim: ConversionStep, task: relocationTask(begun) },
  }

  // Models `relocate_to_workspace`.
  action handOverFailsBeforeItsEnd = all {
    s.task != NoTask,
    s.task != Undo,
    s.claim == ConversionStep,
    s.step != NoConversion,
    s' = { ...s, task: NoTask, claim: Free },
  }

  def handedOver: bool = s.forked and s.place == Worktree and s.agent == Stopped

  // Models `hand_over`.
  action handOverStopsAgent = all {
    s.claim == ConversionStep,
    s.step == ToWorkspace(HandingOver),
    handsOver(s.task),
    not(handedOver),
    val stops = agentRuns or s.agent == Queued
    s' = { ...s,
      forked: true, place: Worktree,
      agent: if (stops) Stopped else s.agent,
      why: if (not(restartsAfter(s.task))) UserStop else if (stops) ConversionStop else s.why,
    },
  }

  // Models `pending::handed_over`.
  def recordsRestart(restarts: bool): State = {
    val recorded = decided(HandedOver(restarts))
    if (recorded.step != NoConversion) recorded
    else { ...recorded,
      task: NoTask, claim: Free,
      userStopped: s.userStopped or s.agent == Stopped,
      why: if (s.agent == Stopped) UserStop else s.why,
    }
  }

  // Models `hand_over`, `relocated_chat`.
  action handOverRecordsRestart = all {
    s.claim == ConversionStep,
    s.step == ToWorkspace(HandingOver),
    handsOver(s.task),
    handedOver,
    s' = recordsRestart(restartsAfter(s.task)),
  }

  // Models `restart_handed_over`, `report_failed_relocation`.
  action handOverEnds(restartFails: bool): bool = all {
    s.claim == ConversionStep,
    s.step == ToWorkspace(RestartingThere),
    handsOver(s.task),
    val after = follows
    s' = { ...s,
      task: Forgetting,
      userStopped: s.userStopped or (after == KeepStopped and s.agent == Stopped),
      agent: if (after == RestartAgent and not(restartFails) and s.agent == Stopped) Queued else s.agent,
      why: if (s.agent != Stopped) s.why
        else if (after == TellHook) HookFailed
        else if (after == RestartAgent and restartFails) Told
        else if (after == RestartAgent) NotStopped
        else UserStop,
    },
  }

  // Models `remove_worked_worktree`, `record_chat_conversion`.
  action convertsToChat = all {
    s.kind == Workspace,
    s.presence == P::Ready,
    s.worktree,
    not(s.moving),
    s.step == NoConversion,
    s.task == NoTask,
    agentRuns,
    s.place == Worktree,
    s' = { ...s, step: ToChat(Waiting), pending: NO_PENDING },
  }

  // Models `remove_worked_worktree`, `record_chat_conversion`,
  // `remove_worktree_of_agentless`.
  action convertsStoppedToChat = all {
    s.kind == Workspace,
    s.presence == P::Ready,
    s.worktree,
    not(s.moving),
    s.step == NoConversion,
    s.task == NoTask,
    s.agent == Stopped,
    s.place == Worktree,
    s' = { ...s, step: ToChat(Waiting), pending: { ...NO_PENDING, held: true } },
  }

  action handOffRemovesWorktree = all {
    s.claim == ConversionStep,
    s.step == ToChat(HandingOff),
    s.task == HandOffTask,
    s.presence == P::Ready or s.presence == P::Failed,
    s' = { ...s,
      presence: P::Removing(P::priorOf(s.presence)), worktree: false,
      agent: if (agentRuns) Stopped else s.agent,
      why: if (agentRuns) ConversionStop else s.why,
    },
  }

  action handOffCommits = all {
    s.claim == ConversionStep,
    s.step == ToChat(HandingOff),
    s.task == HandOffTask,
    P::isRemoving(s.presence),
    val queued = s.agent == Queued
    s' = { ...decided(WorkspaceReplaced(queued)),
      kind: Chat, presence: P::Ready, place: Checkout,
      agent: if (queued) Stopped else s.agent,
      why: if (queued) ConversionStop else s.why,
    },
  }

  // Models `queue_restart`, whose write reads whether a stop held the agent.
  def restarted: State = {
    val stopped = s.agent == Stopped
    val restarts = stopped and not(s.pending.held)
    { ...s,
      task: Forgetting,
      agent: if (restarts) Queued else s.agent,
      userStopped: if (restarts) false else s.userStopped or stopped,
      why: if (restarts) NotStopped else if (stopped) UserStop else s.why,
    }
  }

  // Models `restart_in_chat`.
  action handOffEnds = all {
    s.claim == ConversionStep,
    s.step == ToChat(Restarting),
    s.task == HandOffTask,
    s' = { ...restarted, forked: true, place: Checkout },
  }

  // Models `report_failed_relocation`, `lifecycle::abandoned`.
  action handOffFails = all {
    s.claim == ConversionStep,
    s.step == ToChat(HandingOff),
    s.task == HandOffTask,
    s' = { ...s,
      presence: if (P::isRemoving(s.presence) and not(s.worktree)) P::Failed else P::released(s.presence), step: NoConversion, pending: NO_PENDING,
      task: NoTask, claim: Free,
      why: if (s.agent == Stopped) Told else s.why,
    },
  }

  // Models `convert_agent`, `record_agent_switch`.
  action convertsToAgent = all {
    s.step == NoConversion,
    s.task == NoTask,
    not(s.moving),
    s.presence == P::Ready,
    agentRuns,
    s' = { ...s, step: ToAgent(Waiting), pending: NO_PENDING },
  }

  // Models `record_stopped_switch`.
  action convertsStoppedToAgent = all {
    s.step == NoConversion,
    s.task == NoTask,
    not(s.moving),
    s.presence == P::Ready,
    s.agent == Stopped,
    s' = { ...s, step: ToAgent(Waiting), pending: NO_PENDING },
  }

  // Models `Event::Cancel`.
  action cancels = all {
    s.claim == Free,
    s.step != NoConversion,
    val cancelled = decided(Cancel)
    s' = { ...cancelled,
      why: if (cancelled.step == NoConversion and s.agent == Stopped and s.why == ConversionStop) Told
        else s.why,
    },
  }

  // Models `save_taking`.
  action switchSavesTool = all {
    s.claim == ConversionStep,
    s.step == ToAgent(HandingOff),
    s.task == SwitchTask,
    not(s.forked) or agentRuns,
    s' = { ...s,
      forked: true,
      agent: if (agentRuns) Stopped else s.agent,
      why: if (agentRuns) ConversionStop else s.why,
    },
  }

  // Models `hand_off`.
  action switchRecordsRestart = all {
    s.claim == ConversionStep,
    s.step == ToAgent(HandingOff),
    s.task == SwitchTask,
    s.forked,
    not(agentRuns),
    s' = recordsRestart(true),
  }

  // Models `report_failed_relocation`.
  action switchFails = all {
    s.claim == ConversionStep,
    s.step == ToAgent(HandingOff),
    s.task == SwitchTask,
    s' = { ...s,
      step: NoConversion, pending: NO_PENDING, task: NoTask, claim: Free,
      why: if (s.agent == Stopped and s.why == ConversionStop) Told else s.why,
    },
  }

  // Models `restart_handed_over`.
  action switchEnds = all {
    s.claim == ConversionStep,
    s.step == ToAgent(Restarting),
    s.task == SwitchTask,
    s' = restarted,
  }

  // Models `restart_handed_over`.
  action restartForgets = all {
    s.claim == ConversionStep,
    s.task == Forgetting,
    s' = { ...s, step: NoConversion, pending: NO_PENDING, task: NoTask, claim: Free },
  }

  // Models `change_directory`, `record_directory_change`.
  action changesDirectory = all {
    s.step == NoConversion,
    s.task == NoTask,
    not(s.moving),
    s.presence == P::Ready,
    agentRuns,
    s' = { ...s, step: ToDirectory(Waiting), pending: NO_PENDING },
  }

  // Models `move_space_to` and `begin_stopped_move`, which record the move
  // of a space whose agent is stopped and claim its step at once.
  action changesStoppedDirectory = all {
    s.step == NoConversion,
    s.task == NoTask,
    s.claim == Free,
    not(s.moving),
    s.presence == P::Ready,
    s.agent == Stopped,
    s' = { ...s,
      step: ToDirectory(HandingOff), pending: { ...NO_PENDING, held: true },
      claim: ConversionStep, task: DirectoryTask,
    },
  }

  // Models `move_directory`'s `save_forked` and stop.
  action directoryMoveSaves = all {
    s.claim == ConversionStep,
    s.step == ToDirectory(HandingOff),
    s.task == DirectoryTask,
    not(s.forked) or agentRuns,
    s' = { ...s,
      forked: true,
      agent: if (agentRuns) Stopped else s.agent,
      why: if (agentRuns) ConversionStop else s.why,
    },
  }

  // Models `record::moved_directory`.
  action directoryMoves = all {
    s.claim == ConversionStep,
    s.step == ToDirectory(HandingOff),
    s.task == DirectoryTask,
    s.forked,
    not(agentRuns),
    s' = { ...recordsRestart(true), startedElsewhere: true },
  }

  // Models `record::moved_directory` once the space lost its access to the
  // worktree, and `report_failed_relocation`.
  action directoryMoveFails = all {
    s.claim == ConversionStep,
    s.step == ToDirectory(HandingOff),
    s.task == DirectoryTask,
    s.forked,
    not(agentRuns),
    s' = { ...s,
      step: NoConversion, pending: NO_PENDING, task: NoTask, claim: Free,
      why: if (s.agent == Stopped and s.why == ConversionStop) Told else s.why,
    },
  }

  // Models `restart_handed_over`.
  action directoryMoveEnds = all {
    s.claim == ConversionStep,
    s.step == ToDirectory(Restarting),
    s.task == DirectoryTask,
    s' = restarted,
  }

  // Models `begin_converting_stop`, `hold_converting_agent`: recorded before
  // the stop waits for whatever carries the conversion on.
  action stopRecorded = all {
    s.presence != P::Removed,
    s.agent != Away,
    s' = { ...decided(Held), stopping: true },
  }

  // Models `stop_claimed_space`, `stop_converting_agent`, `stop_and_keep`,
  // which holds the conversion again, since one may have been recorded since.
  action stopCarriedOut = all {
    s.stopping,
    s.task == NoTask,
    not(s.creating),
    s.presence != P::Removed,
    not(P::isRemoving(s.presence)),
    s.agent != Away,
    val held = decided(Held)
    val handsOver = match s.step {
      | ToWorkspace(_) => s.claim == Free and begins(s.step, s.pending, Proceed, HandOver)
      | _ => false
    }
    val handingOver = decide(held.step, held.pending, Proceed)
    if (handsOver)
      s' = { ...held,
        step: nextStep(held.step, handingOver), pending: nextPending(held.step, handingOver),
        stopping: false, claim: ConversionStep, task: HandOverTask(false),
      }
    else
      s' = { ...held, stopping: false, agent: Stopped, why: UserStop, userStopped: true },
  }

  // Models `reserve_space`.
  action userResumes = all {
    s.agent == Stopped,
    not(P::isRemoving(s.presence)),
    not(s.stopping),
    s.task != HandOverTask(false),
    s' = { ...s, agent: Queued, why: NotStopped, userStopped: false },
  }

  // Models `admit_agent`, `ensure_takes_agents`.
  action agentAdmitted = all {
    s.agent == Queued,
    s.step == NoConversion or restarting(s.step),
    not(s.moving),
    s.kind == Chat or s.presence == P::Ready,
    s' = { ...s, agent: Working, forked: false, startedElsewhere: false },
  }

  action turnEnds = all {
    s.agent == Working,
    s' = { ...s, agent: Idle },
  }

  action turnStarts = all {
    s.agent == Idle,
    s' = { ...s, agent: Working },
  }

  // Models `hand_over_before_removal`, `remove_space`.
  action removes = all {
    s.task == NoTask,
    s.claim == Free,
    not(s.moving),
    s.presence == P::Ready or s.presence == P::Failed or (P::isPreparing(s.presence) and s.preparing == 0),
    not(s.creating),
    s' = { ...s,
      presence: P::Removed, worktree: false, step: NoConversion, pending: NO_PENDING,
      agent: Away, why: NotStopped, userStopped: false, opening: false, undoing: false, stopping: false,
    },
  }

  // Models `claim_move`, `prepare_moving`.
  action moveTakes = all {
    s.task == NoTask,
    s.claim == Free,
    not(s.moving),
    s.presence == P::Ready,
    turnEnded,
    s' = { ...s,
      moving: true, claim: MoveWorker,
      agent: if (agentRuns or s.agent == Queued) Stopped else s.agent,
      why: if (agentRuns or s.agent == Queued) MoveStop else s.why,
    },
  }

  // Models `finish_interrupted_moves`.
  action moveSweeps = all {
    s.moving,
    s.claim == Free,
    s.task == NoTask,
    s' = { ...s, claim: MoveWorker },
  }

  // Models `end_moved_space`.
  action moveEnds = all {
    s.claim == MoveWorker,
    s' = { ...s,
      moving: false, claim: Free, presence: P::Removed, worktree: false,
      step: NoConversion, pending: NO_PENDING,
      agent: Away, why: NotStopped, userStopped: false, opening: false, undoing: false, stopping: false,
    },
  }

  // Models `stays_here`.
  action moveStays = all {
    s.claim == MoveWorker,
    s' = { ...s,
      moving: false, claim: Free,
      agent: if (s.agent == Stopped and s.why == MoveStop) Queued else s.agent,
      why: if (s.agent == Stopped and s.why == MoveStop) NotStopped else s.why,
    },
  }

  // Another space takes the removed one's place, so a trace goes on.
  action spaceReplaced(hasWorktree: bool): bool = all {
    s.presence == P::Removed,
    s' = { ...WORKING_CHAT,
      operations: s.operations, worktree: hasWorktree,
      kind: if (hasWorktree) Workspace else Chat,
      place: if (hasWorktree) Worktree else Checkout,
    },
  }

  action daemonRestarts = all {
    s' = { ...s,
      claim: Free, task: NoTask, creating: false, opening: false, undoing: false, stopping: false,
      presence: if (P::isRemoving(s.presence)) P::Failed else s.presence,
    },
  }

  // What interrupts a conversion comes seldom, so that most run to their end.
  action interruption = any {
    handOverFailsBeforeItsEnd,
    handOffFails,
    switchFails,
    directoryMoveFails,
    cancels,
    stopRecorded,
    removes,
    moveTakes,
    daemonRestarts,
  }

  action step = {
    nondet a = Set(true, false).oneOf()
    nondet b = Set(true, false).oneOf()
    nondet interrupts = 1.to(6).oneOf()
    any {
      convertsToWorkspace,
      creationMakesWorktree(a),
      preparationRecorded,
      creationFails(a),
      undoBegins,
      giveBackFails,
      giveBackHolds,
      giveBackRemovesWorktree,
      giveBackRestoresChat,
      setupEnds(a),
      preparationEnds(b),
      setupRetried,
      relocationBegins,
      handOverStopsAgent,
      handOverRecordsRestart,
      handOverEnds(a),
      convertsToChat,
      convertsStoppedToChat,
      handOffRemovesWorktree,
      handOffCommits,
      handOffEnds,
      convertsToAgent,
      convertsStoppedToAgent,
      switchSavesTool,
      switchRecordsRestart,
      switchEnds,
      changesDirectory,
      changesStoppedDirectory,
      directoryMoveSaves,
      directoryMoves,
      directoryMoveEnds,
      restartForgets,
      stopCarriedOut,
      userResumes,
      agentAdmitted,
      turnEnds,
      turnStarts,
      moveSweeps,
      moveEnds,
      moveStays,
      spaceReplaced(a),
      all { interrupts == 1, interruption },
      // Its request soon goes on, so few traces would otherwise see it fail.
      all { interrupts <= 2, openingFails },
      // A move ends soon, so few traces would otherwise exit during one.
      all { s.claim == MoveWorker, daemonRestarts },
    }
  }

  val aChatHasNoWorktree = s.kind == Chat implies not(s.worktree)

  val aConversionMatchesTheKind = match s.step {
    | ToWorkspace(_) => s.kind == Workspace
    | ToChat(h) => if (h == Restarting) s.kind == Chat else s.kind == Workspace
    | _ => true
  }

  val aWorkspaceWithoutWorktreeWaitsForRepair =
    s.kind == Workspace and not(s.worktree) and P::isLive(s.presence) and not(s.creating)
      implies (s.presence == P::Failed or P::isPreparing(s.presence) or P::isRemoving(s.presence))

  val theAgentRunsWhereTheSpaceIs =
    agentRuns and (s.step == NoConversion or restarting(s.step))
      implies ((s.place == Worktree) == (s.kind == Workspace))

  val theAgentRunsInTheDirectoryItsSpaceWorksIn =
    agentRuns and (s.step == NoConversion or restarting(s.step)) implies not(s.startedElsewhere)

  val aConversionStrandsNoAgent =
    s.step == NoConversion and s.task == NoTask and s.agent == Stopped
      implies s.why != ConversionStop

  val aUserStopStands = s.userStopped implies not(agentRuns or s.agent == Queued)

  val aConversionRestartsNoAgentBeforeItsPreparation =
    s.opening implies s.step != ToWorkspace(RestartingThere)

  val invariants = and {
    aChatHasNoWorktree,
    aConversionMatchesTheKind,
    aWorkspaceWithoutWorktreeWaitsForRepair,
    theAgentRunsWhereTheSpaceIs,
    theAgentRunsInTheDirectoryItsSpaceWorksIn,
    aConversionStrandsNoAgent,
    aUserStopStands,
    aConversionRestartsNoAgentBeforeItsPreparation,
  }

  action prepared = init
    .then(turnEnds)
    .then(convertsToWorkspace)
    .then(creationMakesWorktree(true))
    .then(preparationRecorded)

  run aChatBecomesAWorkspaceTest =
    prepared
      .then(setupEnds(false))
      .then(preparationEnds(false))
      .expect(s.step == ToWorkspace(Prepared))
      .then(relocationBegins)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .then(handOverEnds(false))
      .then(restartForgets)
      .then(agentAdmitted)
      .expect(s.kind == Workspace and s.agent == Working and s.place == Worktree and s.forked == false)

  run aReadyWorktreeWaitsForItsPreparationTest =
    init
      .then(turnEnds)
      .then(convertsToWorkspace)
      .then(creationMakesWorktree(false))
      .expect(s.presence == P::Ready and due == NoEffect)
      .then(preparationRecorded)
      .expect(due == NoEffect)
      .then(preparationEnds(true))
      .expect(due == HandOver and s.pending.hookFailed)

  run aFailedWorktreeGivesTheChatBackTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails(false))
      .expect(s.step == ToWorkspace(Undoing) and s.undoing)
      .then(undoBegins)
      .then(giveBackHolds)
      .then(giveBackRestoresChat)
      .expect(s.kind == Chat and s.step == NoConversion and s.agent == Working and s.place == Checkout)

  run aRetryTakesOverFromAnUndoTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails(false))
      .then(setupRetried)
      .expect(s.step == ToWorkspace(Repairing))
      .then(undoBegins)
      .expect(s.task == NoTask and s.claim == Free)
      .then(creationMakesWorktree(true))
      .expect(s.kind == Workspace and s.step == ToWorkspace(Repairing))

  run aFailedUndoWaitsForRepairTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails(false))
      .then(undoBegins)
      .then(giveBackHolds)
      .then(giveBackFails)
      .expect(s.kind == Workspace and s.presence == P::Failed and s.step == ToWorkspace(Repairing))

  run aRestartRepeatsTheUndoTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails(false))
      .then(undoBegins)
      .then(giveBackHolds)
      .then(daemonRestarts)
      .expect(s.presence == P::Failed and s.step == ToWorkspace(Undoing))
      .then(relocationBegins)
      .then(giveBackHolds)
      .then(giveBackRestoresChat)
      .expect(s.kind == Chat and s.step == NoConversion)

  run aCancelledSetupWaitsForTheRepairTest =
    prepared
      .then(setupEnds(true))
      .then(preparationEnds(false))
      .expect(s.presence == P::Failed and due == NoEffect)
      .then(setupRetried)
      .then(setupEnds(false))
      .then(preparationEnds(false))
      .expect(due == HandOver)

  run aFailedHookStopsTheAgentTest =
    prepared
      .then(setupEnds(false))
      .then(preparationEnds(true))
      .then(relocationBegins)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .then(handOverEnds(false))
      .then(restartForgets)
      .expect(s.agent == Stopped and s.why == HookFailed and s.place == Worktree)

  run aStopHandsTheAgentOverWhileItPreparesTest =
    init
      .then(convertsToWorkspace)
      .then(creationMakesWorktree(true))
      .then(preparationRecorded)
      .then(stopRecorded)
      .then(stopCarriedOut)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .expect(s.step == NoConversion and s.agent == Stopped and s.place == Worktree
        and s.why == UserStop and s.forked)

  run aWorkspaceBecomesAChatTest =
    init
      .then(all { s' = { ...s, kind: Workspace, presence: P::Ready, worktree: true, place: Worktree } })
      .then(convertsToChat)
      .then(turnEnds)
      .then(relocationBegins)
      .then(handOffRemovesWorktree)
      .then(handOffCommits)
      .then(handOffEnds)
      .then(restartForgets)
      .then(agentAdmitted)
      .expect(s.kind == Chat and not(s.worktree) and s.agent == Working and s.place == Checkout)

  action stoppedBeforeChat = init
    .then(all { s' = { ...s, kind: Workspace, presence: P::Ready, worktree: true, place: Worktree } })
    .then(convertsToChat)
    .then(stopRecorded)
      .then(stopCarriedOut)

  run aResumeBeforeTheHandOffRestartsTheAgentInTheChatTest =
    stoppedBeforeChat
      .then(userResumes)
      .then(relocationBegins)
      .then(handOffRemovesWorktree)
      .then(handOffCommits)
      .expect(s.step == ToChat(Restarting) and not(s.pending.held))
      .then(handOffEnds)
      .then(restartForgets)
      .expect(s.step == NoConversion and s.agent == Queued and s.why == NotStopped)
      .then(agentAdmitted)
      .expect(s.kind == Chat and s.place == Checkout and s.agent == Working)

  run aStoppedAgentsWorktreeRemovalKeepsItStoppedTest =
    init
      .then(all { s' = { ...s,
        kind: Workspace, presence: P::Ready, worktree: true, place: Worktree,
        agent: Stopped, why: UserStop, userStopped: true,
      } })
      .then(convertsStoppedToChat)
      .then(relocationBegins)
      .then(handOffRemovesWorktree)
      .then(handOffCommits)
      .then(handOffEnds)
      .then(restartForgets)
      .expect(s.kind == Chat and not(s.worktree) and s.agent == Stopped and s.why == UserStop)

  run aStopHoldsTheChatsAgentTest =
    stoppedBeforeChat
      .expect(s.pending.held)
      .then(relocationBegins)
      .then(handOffRemovesWorktree)
      .then(handOffCommits)
      .then(handOffEnds)
      .then(restartForgets)
      .expect(s.kind == Chat and s.agent == Stopped and s.why == UserStop)

  action movingWhileItConverts = init
    .then(all { s' = { ...s, kind: Workspace, presence: P::Ready, worktree: true, place: Worktree } })
    .then(convertsToChat)
    .then(turnEnds)
    .then(moveTakes)

  run aMoveHoldsTheConversionsStepTest =
    movingWhileItConverts
      .expect(due == HandOver and s.claim == MoveWorker)
      .then(relocationBegins)
      .fail()

  run aConversionGoesOnOnceTheMoveLetsGoTest =
    movingWhileItConverts
      .then(moveStays)
      .then(relocationBegins)
      .expect(s.claim == ConversionStep and s.step == ToChat(HandingOff))

  run aStopWhileAMoveHoldsTheSpaceStandsTest =
    prepared
      .then(setupEnds(false))
      .then(preparationEnds(false))
      .then(moveTakes)
      .then(stopRecorded)
      .then(stopCarriedOut)
      .expect(s.pending.held and s.step == ToWorkspace(Prepared))
      .then(moveStays)
      .then(relocationBegins)
      .expect(s.pending.held)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .expect(s.step == NoConversion and s.agent == Stopped and s.userStopped and s.place == Worktree)

  action switchRecorded = init
    .then(convertsToAgent)
    .then(turnEnds)
    .then(relocationBegins)
    .then(switchSavesTool)
    .then(switchRecordsRestart)

  run aRestartRepeatsTheAgentsRestartTest =
    switchRecorded
      .then(daemonRestarts)
      .expect(s.step == ToAgent(Restarting) and s.agent == Stopped and s.why == ConversionStop)
      .then(relocationBegins)
      .then(switchEnds)
      .then(restartForgets)
      .expect(s.step == NoConversion and s.agent == Queued and s.why == NotStopped)

  run aRepeatedRestartStartsNoSecondAgentTest =
    switchRecorded
      .then(switchEnds)
      .then(daemonRestarts)
      .then(agentAdmitted)
      .expect(s.step == ToAgent(Restarting) and s.agent == Working)
      .then(relocationBegins)
      .then(switchEnds)
      .then(restartForgets)
      .expect(s.step == NoConversion and s.agent == Working)

  run anAgentContinuesInItsNewDirectoryOnceItsTurnEndsTest =
    init
      .then(changesDirectory)
      .expect(due == NoEffect)
      .then(turnEnds)
      .then(relocationBegins)
      .then(directoryMoveSaves)
      .then(directoryMoves)
      .expect(s.step == ToDirectory(Restarting) and s.agent == Stopped and s.startedElsewhere)
      .then(directoryMoveEnds)
      .then(restartForgets)
      .then(agentAdmitted)
      .expect(s.step == NoConversion and s.agent == Working and not(s.startedElsewhere))

  run aStopHoldsTheAgentThatChangesDirectoryTest =
    init
      .then(changesDirectory)
      .then(stopRecorded)
      .then(stopCarriedOut)
      .then(relocationBegins)
      .then(directoryMoveSaves)
      .then(directoryMoves)
      .expect(s.step == NoConversion and s.agent == Stopped and s.why == UserStop
        and s.startedElsewhere)
      .then(userResumes)
      .then(agentAdmitted)
      .expect(s.agent == Working and not(s.startedElsewhere))

  run aStoppedAgentsSpaceMovesAtOnceAndItsAgentStaysStoppedTest =
    init
      .then(stopRecorded)
      .then(stopCarriedOut)
      .then(changesStoppedDirectory)
      .expect(s.claim == ConversionStep and s.agent == Stopped)
      .then(directoryMoveSaves)
      .then(directoryMoves)
      .expect(s.step == NoConversion and s.claim == Free and s.agent == Stopped
        and s.startedElsewhere)
      .then(userResumes)
      .then(agentAdmitted)
      .expect(s.agent == Working and not(s.startedElsewhere))

  run aLostAccessTellsTheUserOfTheStoppedAgentTest =
    init
      .then(changesDirectory)
      .then(turnEnds)
      .then(relocationBegins)
      .then(directoryMoveSaves)
      .then(directoryMoveFails)
      .expect(s.step == NoConversion and s.agent == Stopped and s.why == Told
        and not(s.startedElsewhere))

  run aStopWaitsForTheCreationItMeetsTest =
    init
      .then(convertsToWorkspace)
      .then(stopRecorded)
      .expect(s.pending.held)
      .then(stopCarriedOut)
      .fail()

  run aStopDuringTheHandOffKeepsTheAgentDownTest =
    init
      .then(convertsToAgent)
      .then(turnEnds)
      .then(relocationBegins)
      .then(switchSavesTool)
      .then(stopRecorded)
      .then(switchRecordsRestart)
      .expect(s.step == NoConversion and s.agent == Stopped)
      .then(stopCarriedOut)
      .expect(s.agent == Stopped and s.userStopped)

  run aStopAheadOfTheRestartKeepsItOutOfTheQueueTest =
    switchRecorded
      .then(stopRecorded)
      .then(switchEnds)
      .expect(s.agent == Stopped and s.why == UserStop)

  run aStopTakesTheRestartOutOfTheQueueTest =
    switchRecorded
      .then(switchEnds)
      .then(stopRecorded)
      .then(restartForgets)
      .then(stopCarriedOut)
      .expect(s.step == NoConversion and s.agent == Stopped and s.userStopped)
      .then(agentAdmitted)
      .fail()

  action settingUp = prepared
    .then(setupEnds(false))

  run theHandOverWaitsForThePostSetupHookTest =
    settingUp
      .then(daemonRestarts)
      .expect(due == NoEffect)
      .then(preparationEnds(false))
      .expect(due == HandOver)

  run aPreparationThatEndsAfterItsConversionChangesNothingTest =
    prepared
      .then(stopRecorded)
      .then(stopCarriedOut)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .then(setupEnds(false))
      .then(preparationEnds(true))
      .expect(s.step == NoConversion and s.agent == Stopped and s.why == UserStop)

  run aRemovalEndsTheConversionTest =
    init
      .then(convertsToAgent)
      .then(removes)
      .expect(s.step == NoConversion)
      .then(relocationBegins)
      .fail()

  run aRemovalWaitsForTheHandOffTest =
    init
      .then(convertsToAgent)
      .then(turnEnds)
      .then(relocationBegins)
      .then(removes)
      .fail()

  run aCancelledSwitchLeavesTheAgentAsItWasTest =
    init
      .then(convertsToAgent)
      .then(cancels)
      .expect(s.step == NoConversion and s.agent == Working and not(s.forked))

  run aStoppedAgentsWorkGoesOverAtOnceTest =
    init
      .then(stopRecorded)
      .then(stopCarriedOut)
      .then(convertsStoppedToAgent)
      .expect(due == HandOver)
      .then(relocationBegins)
      .then(switchSavesTool)
      .then(switchRecordsRestart)
      .then(switchEnds)
      .then(restartForgets)
      .expect(s.agent == Queued and not(s.userStopped))
}
