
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

  // Models `restart_in_workspace`, `tell_failed_hook`, `Follows`.
  type After = RestartAgent | TellHook | KeepStopped

  // Models `Handovers`.
  type Task =
    | NoTask
    | Creation
    | Undo
    | HandOverTask(After)
    | HandOffTask
    | SwitchTask
    | DirectoryTask
    | Forgetting

  pure def handsOver(t: Task): bool = match t { | HandOverTask(_) => true | _ => false }

  pure def afterOf(t: Task): After = match t { | HandOverTask(after) => after | _ => KeepStopped }

  type State = {
    kind: Kind,
    presence: P::Presence,
    worktree: bool,
    moving: bool,
    step: Step,
    pending: Pending,
    claim: Holder,
    task: Task,
    creating: bool,
    preparing: int,
    followed: bool,
    ending: Ending,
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

  pure val NO_ENDING: Ending = { operation: 0, hookFails: false }

  action init = all {
    s' = {
      kind: Chat, presence: P::Ready, worktree: false, moving: false,
      step: NoConversion, pending: NO_PENDING, claim: Free, task: NoTask,
      creating: false, preparing: 0, followed: false, ending: NO_ENDING, operations: 0,
      agent: Working, place: Checkout, why: NotStopped, forked: false, userStopped: false,
      startedElsewhere: false,
    },
  }

  // Models `pending::change`.
  def decided(e: Event): State = {
    val d = decide(s.step, s.pending, e)
    { ...s, step: nextStep(s.step, d), pending: nextPending(s.step, d) }
  }

  def agentRuns: bool = s.agent == Working or s.agent == Idle

  // Models `turn_ended`.
  def turnEnded: bool = s.agent != Working

  // Models `convert_to_workspace`, `create_converted`.
  action convertsToWorkspace = all {
    s.kind == Chat,
    s.presence == P::Ready,
    s.step == NoConversion,
    s.task == NoTask,
    agentRuns,
    s' = { ...s,
      kind: Workspace, presence: P::Preparing(P::SettingUp), worktree: false,
      step: ToWorkspace(Creating), pending: NO_PENDING,
      task: Creation, creating: true,
    },
  }

  // Models `finish_materialization`, `begin_recorded`, `record_preparation`.
  action creationMakesWorktree = all {
    s.creating,
    P::isPreparing(s.presence),
    val operation = s.operations + 1
    val recorded = decided(PreparationStarted(operation))
    s' = { ...recorded,
      worktree: true, creating: false,
      preparing: operation, followed: true, operations: operation,
      task: if (s.task == Creation) NoTask else s.task,
    },
  }

  // Models `fail_creation`.
  action creationFails = all {
    s.creating,
    P::isPreparing(s.presence) or s.presence == P::Failed,
    val failed = decided(WorktreeFailed)
    s' = { ...failed,
      presence: P::Failed, creating: false,
      task: if (s.task == Creation) Undo else s.task,
    },
  }

  // Models `undo_failed_worktree`, `begin_step`.
  action undoBegins = all {
    s.task == Undo,
    s.claim == Free,
    s.step != NoConversion,
    if (begins(s.step, s.pending, Proceed, GiveChatBack))
      s' = { ...decided(Proceed), claim: ConversionStep }
    else
      s' = { ...s, task: NoTask },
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

  // Models `prepare`, `fail_preparation`.
  action preparationEnds(setupFails: bool, hookFails: bool): bool = all {
    s.preparing != 0,
    s.presence == P::Preparing(P::SettingUp),
    not(s.creating),
    s' = { ...s,
      presence: if (setupFails) P::Failed else P::Ready,
      preparing: 0,
      ending: if (s.followed) { operation: s.preparing, hookFails: hookFails and not(setupFails) }
        else NO_ENDING,
    },
  }

  // Models `keep_preparation_end`, `record_prepared`.
  action preparationEndKept = all {
    s.ending != NO_ENDING,
    s.task == NoTask,
    s' = { ...decided(PreparationEnded(s.ending)), ending: NO_ENDING },
  }

  // Models `claim_pending_worktree`, `lifecycle::move_to`.
  action setupRetried = all {
    s.kind == Workspace,
    s.presence == P::Failed or (P::isPreparing(s.presence) and s.preparing == 0),
    not(s.creating),
    s.ending == NO_ENDING,
    val retried = decided(PreparationRetried)
    if (s.worktree)
      val operation = s.operations + 1
      s' = { ...retried,
        presence: P::Preparing(P::SettingUp),
        preparing: operation, followed: true, operations: operation,
      }
    else
      s' = { ...retried, presence: P::Preparing(P::SettingUp), creating: true },
  }

  // Models `preparation_over`.
  def preparationOver: bool = or {
    s.pending.preparation == 0,
    not(s.followed),
    s.preparing != s.pending.preparation and s.ending.operation != s.pending.preparation,
  }

  // Models `step_due`, `hand_over_due`.
  def due: Effect = if (restarting(s.step)) Restart else match s.step {
    | NoConversion => NoEffect
    | ToWorkspace(w) =>
      if (w == Undoing) GiveChatBack
      else if (s.presence == P::Ready and (w == Prepared or preparationOver) and turnEnded) HandOver
      else NoEffect
    | ToChat(_) => if (turnEnded) HandOver else NoEffect
    | ToAgent(_) => if (turnEnded) HandOver else NoEffect
    | ToDirectory(_) => if (turnEnded) HandOver else NoEffect
  }

  def relocationTask(begun: State): Task = match begun.step {
    | ToWorkspace(w) =>
      if (w == Undoing) Undo
      else HandOverTask(
        if (begun.pending.hookFailed) TellHook
        else if (begun.pending.held) KeepStopped
        else RestartAgent
      )
    | ToChat(_) => HandOffTask
    | ToAgent(_) => SwitchTask
    | ToDirectory(_) => DirectoryTask
    | NoConversion => NoTask
  }

  // Models `relocate_finished_turns`, `relocate`.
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
    s.task != Creation and s.task != Undo,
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
      why: if (afterOf(s.task) == KeepStopped) UserStop else if (stops) ConversionStop else s.why,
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
    s' = recordsRestart(afterOf(s.task) != KeepStopped),
  }

  // Models `restart_handed_over`, `report_failed_relocation`.
  action handOverEnds(restartFails: bool): bool = all {
    s.claim == ConversionStep,
    s.step == ToWorkspace(RestartingThere),
    handsOver(s.task),
    val after = afterOf(s.task)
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

  // Models `restart_in_chat`.
  action handOffEnds = all {
    s.claim == ConversionStep,
    s.step == ToChat(Restarting),
    s.task == HandOffTask,
    val restarts = not(s.pending.held) and s.agent == Stopped
    s' = { ...s,
      task: Forgetting, forked: true, place: Checkout,
      agent: if (restarts) Queued else s.agent,
      why: if (restarts) NotStopped else s.why,
    },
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

  // Models `restart_handed_over`.
  action switchEnds = all {
    s.claim == ConversionStep,
    s.step == ToAgent(Restarting),
    s.task == SwitchTask,
    val restarts = not(s.pending.held) and s.agent == Stopped
    s' = { ...s,
      task: Forgetting,
      agent: if (restarts) Queued else s.agent,
      why: if (restarts) NotStopped else s.why,
    },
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
    val restarts = not(s.pending.held) and s.agent == Stopped
    s' = { ...s,
      task: Forgetting,
      agent: if (restarts) Queued else s.agent,
      why: if (restarts) NotStopped else s.why,
    },
  }

  // Models `stop_converting_agent`, `settle_for_stop`, `stop_and_keep`.
  action userStops = all {
    s.task == NoTask,
    s.presence != P::Removed,
    not(P::isRemoving(s.presence)),
    s.agent != Away,
    val held = decided(Held)
    val handsOver = match s.step {
      | ToWorkspace(_) => s.claim == Free and begins(s.step, s.pending, Proceed, HandOver)
      | _ => false
    }
    // Models `hold_converting_agent`.
    val handingOver = decide(held.step, held.pending, Proceed)
    if (handsOver)
      s' = { ...held,
        step: nextStep(held.step, handingOver), pending: nextPending(held.step, handingOver),
        claim: ConversionStep, task: HandOverTask(KeepStopped),
      }
    else
      s' = { ...held, agent: Stopped, why: UserStop, userStopped: true },
  }

  // Models `reserve_space`.
  action userResumes = all {
    s.agent == Stopped,
    not(P::isRemoving(s.presence)),
    s.task != HandOverTask(KeepStopped),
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
      agent: Away, why: NotStopped, userStopped: false, ending: NO_ENDING,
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
      agent: Away, why: NotStopped, userStopped: false, ending: NO_ENDING,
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

  action daemonRestarts = all {
    s' = { ...s,
      claim: Free, task: NoTask, creating: false,
      followed: false, ending: NO_ENDING,
      presence: if (P::isRemoving(s.presence)) P::Failed else s.presence,
    },
  }

  action step = {
    nondet a = Set(true, false).oneOf()
    nondet b = Set(true, false).oneOf()
    any {
      convertsToWorkspace,
      creationMakesWorktree,
      creationFails,
      undoBegins,
      giveBackHolds,
      giveBackRemovesWorktree,
      giveBackRestoresChat,
      giveBackFails,
      preparationEnds(a, b),
      preparationEndKept,
      setupRetried,
      relocationBegins,
      handOverFailsBeforeItsEnd,
      handOverStopsAgent,
      handOverRecordsRestart,
      handOverEnds(a),
      convertsToChat,
      convertsStoppedToChat,
      handOffRemovesWorktree,
      handOffCommits,
      handOffEnds,
      handOffFails,
      convertsToAgent,
      switchSavesTool,
      switchRecordsRestart,
      switchEnds,
      changesDirectory,
      changesStoppedDirectory,
      directoryMoveSaves,
      directoryMoves,
      directoryMoveFails,
      directoryMoveEnds,
      restartForgets,
      userStops,
      userResumes,
      agentAdmitted,
      turnEnds,
      turnStarts,
      removes,
      moveTakes,
      moveSweeps,
      moveEnds,
      moveStays,
      daemonRestarts,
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

  val invariants = and {
    aChatHasNoWorktree,
    aConversionMatchesTheKind,
    aWorkspaceWithoutWorktreeWaitsForRepair,
    theAgentRunsWhereTheSpaceIs,
    theAgentRunsInTheDirectoryItsSpaceWorksIn,
    aConversionStrandsNoAgent,
    aUserStopStands,
  }

  action prepared = init
    .then(turnEnds)
    .then(convertsToWorkspace)
    .then(creationMakesWorktree)

  run aChatBecomesAWorkspaceTest =
    prepared
      .then(preparationEnds(false, false))
      .then(preparationEndKept)
      .expect(s.step == ToWorkspace(Prepared))
      .then(relocationBegins)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .then(handOverEnds(false))
      .then(restartForgets)
      .then(agentAdmitted)
      .expect(s.kind == Workspace and s.agent == Working and s.place == Worktree and s.forked == false)

  run aFailedWorktreeGivesTheChatBackTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails)
      .expect(s.step == ToWorkspace(Undoing) and s.task == Undo)
      .then(undoBegins)
      .then(giveBackHolds)
      .then(giveBackRestoresChat)
      .expect(s.kind == Chat and s.step == NoConversion and s.agent == Working and s.place == Checkout)

  run aRetryTakesOverFromAnUndoTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails)
      .then(setupRetried)
      .expect(s.step == ToWorkspace(Repairing))
      .then(undoBegins)
      .expect(s.task == NoTask and s.claim == Free)
      .then(creationMakesWorktree)
      .expect(s.kind == Workspace and s.step == ToWorkspace(Repairing))

  run aFailedUndoWaitsForRepairTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails)
      .then(undoBegins)
      .then(giveBackHolds)
      .then(giveBackFails)
      .expect(s.kind == Workspace and s.presence == P::Failed and s.step == ToWorkspace(Repairing))

  run aRestartRepeatsTheUndoTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails)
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
      .then(preparationEnds(true, false))
      .then(preparationEndKept)
      .expect(s.presence == P::Failed and due == NoEffect)
      .then(setupRetried)
      .then(preparationEnds(false, false))
      .expect(due == HandOver)

  run aFailedHookStopsTheAgentTest =
    prepared
      .then(preparationEnds(false, true))
      .then(preparationEndKept)
      .then(relocationBegins)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .then(handOverEnds(false))
      .then(restartForgets)
      .expect(s.agent == Stopped and s.why == HookFailed and s.place == Worktree)

  run aStopHandsTheAgentOverWhileItPreparesTest =
    init
      .then(convertsToWorkspace)
      .then(creationMakesWorktree)
      .then(userStops)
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
    .then(userStops)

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
      .then(preparationEnds(false, false))
      .then(preparationEndKept)
      .then(moveTakes)
      .then(userStops)
      .expect(s.pending.held and s.step == ToWorkspace(Prepared))
      .then(moveStays)
      .then(relocationBegins)
      .expect(s.task == HandOverTask(KeepStopped))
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
      .then(userStops)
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
      .then(userStops)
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
}
