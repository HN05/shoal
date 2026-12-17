// A space's conversion, as docs/design/spaces.md describes it: a chat
// becoming a workspace, a workspace becoming a chat, or its work going over
// to another agent tool, with the agent's hand-over, what a failed step
// undoes, and what a stop, a failed setup, a removal, a move or a daemon
// restart between two steps leaves. Each action names the code whose
// decision it models.

// The closed sets of a conversion's steps and its decisions over them
// (`conversions::steps`, `conversions::decide`).
module conversionSteps {
  // Where a chat's conversion into a workspace stands (`ToWorkspaceState`).
  // `RestartingThere` is its `Restarting`, named apart from the
  // `HandoffStep` of that name.
  type WorkspaceStep =
    | Creating
    | Preparing
    | Prepared
    | HandingOver
    | Undoing
    | Repairing
    | RestartingThere

  // Where a conversion that waits for the agent's turn stands
  // (`HandoffState`).
  type HandoffStep = Waiting | HandingOff | Restarting

  // The space's conversion, by its kind; `NoConversion` stands for none.
  type Step =
    | NoConversion
    | ToWorkspace(WorkspaceStep)
    | ToChat(HandoffStep)
    | ToAgent(HandoffStep)

  // Whether the agent was handed over and only its restart remains
  // (`Step::restarts`).
  pure def restarting(s: Step): bool =
    s == ToWorkspace(RestartingThere) or s == ToChat(Restarting) or s == ToAgent(Restarting)

  // What the conversion's record holds that its decisions read
  // (`Pending`): the preparation its agent waits for, 0 for none, whether
  // that preparation's post-setup hook failed, and whether a stop held the
  // agent that carries on.
  type Pending = { preparation: int, hookFailed: bool, held: bool }

  pure val NO_PENDING: Pending = { preparation: 0, hookFailed: false, held: false }

  // How a preparation ended (`Event::PreparationEnded`).
  type Ending = { operation: int, hookFails: bool }

  // What happens to a conversion (`Event`).
  type Event =
    | PreparationStarted(int)
    | PreparationEnded(Ending)
    | Held
    | Proceed
    | WorktreeFailed
    | Cancel
    | UndoFailed
    | PreparationRetried
    // The agent was handed over; true when its restart follows, false when
    // the stop that handed it over keeps it as it is.
    | HandedOver(bool)
    | WorkspaceReplaced(bool)

  // Where the decision takes the conversion (`Next`): `MoveTo` records a
  // step, even the one it stands at, and `Finish` ends the conversion.
  type Next = Stay | MoveTo(Step) | Finish

  // The step that follows the decision (`Effect`).
  type Effect = NoEffect | HandOver | GiveChatBack | Restart

  type Decision = { next: Next, pending: Pending, effect: Effect }

  pure def stays(p: Pending): Decision = { next: Stay, pending: p, effect: NoEffect }

  pure def finishes(p: Pending): Decision = { next: Finish, pending: p, effect: NoEffect }

  // A chat's conversion into a workspace (`to_workspace`): a worktree that
  // failed gives the chat back, and from then on a failed undo or a retry
  // makes it wait for the workspace's repair. A stop holds it in any step.
  // Once the agent was handed over, its restart follows, which tells the
  // user of a failed hook, unless a stop held it.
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

  // How `e` changes the conversion that stands at `s` (`decide`).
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
    | ToAgent(h) => match e {
      | HandedOver(restarts) =>
        if (h == Restarting) stays(p)
        else if (restarts and not(p.held))
          { next: MoveTo(ToAgent(Restarting)), pending: p, effect: Restart }
        else finishes(p)
      | _ => afterTurn(h, p, e, x => ToAgent(x))
    }
  }

  // The step a decision leaves the conversion at (`pending::apply`).
  pure def nextStep(s: Step, d: Decision): Step = match d.next {
    | Stay => s
    | MoveTo(target) => target
    | Finish => NoConversion
  }

  pure def nextPending(s: Step, d: Decision): Pending =
    if (nextStep(s, d) == NoConversion) NO_PENDING else d.pending

  // Whether a step begins for `e`: its decision records a step whose effect
  // is `expected` (`pending::begin_step`).
  pure def begins(s: Step, p: Pending, e: Event, expected: Effect): bool = {
    val d = decide(s, p, e)
    match d.next {
      | MoveTo(_) => d.effect == expected
      | _ => false
    }
  }

  // Whether giving the chat back may hold its workspace: only while the
  // conversion still undoes (`give_back`).
  pure def givesBack(s: Step): bool = s == ToWorkspace(Undoing)
}

module conversions {
  import conversionSteps.*
  import presence as P from "../../shoal-protocol/specs/presence"

  // The kind of the space's record: one transaction turns it into the
  // other kind, keeping its ID (`record::replace_chat`,
  // `record::restore_chat`, `record::replace_workspace`).
  type Kind = Chat | Workspace

  // Where the space's agent runs, or continues once restored: the
  // repository's checkout, where a chat runs, or the workspace's worktree.
  type Place = Checkout | Worktree

  // The space's agent: running, between turns, stopped with its session
  // kept for `shoal resume`, waiting in the agent queue, or gone with the
  // space, as a removal or a move takes it.
  type Run = Working | Idle | Stopped | Queued | Away

  // Why a stopped agent stays stopped, as the user hears of it: a stop, a
  // post-setup hook that failed, a failure the user was told of, a
  // conversion's own stop, or a move.
  type Why = NotStopped | UserStop | HookFailed | Told | ConversionStop | MoveStop

  // What holds the space's `OperationStep` claim in this daemon run: a
  // conversion's step or a move's worker, which exclude each other.
  type Holder = Free | ConversionStep | MoveWorker

  // What follows a hand-over to the workspace: restart the agent there
  // (`restart_in_workspace`), tell the user of the failed hook
  // (`tell_failed_hook`), or leave the agent as the stop that handed it
  // over, or held it, keeps it (`Follows`).
  type After = RestartAgent | TellHook | KeepStopped

  // What runs under the conversions' hand-overs, which one task holds at a
  // time (`Handovers`): a chat's conversion making its workspace, giving
  // the chat back, handing the agent over to the workspace, handing a
  // workspace off to the chat, or switching the agent tool.
  type Task =
    | NoTask
    | Creation
    | Undo
    | HandOverTask(After)
    | HandOffTask
    | SwitchTask
    // The agent's restart ran, and the conversion is forgotten next.
    | Forgetting

  pure def handsOver(t: Task): bool = match t { | HandOverTask(_) => true | _ => false }

  // What a hand-over to the workspace does once it forgot the conversion.
  pure def afterOf(t: Task): After = match t { | HandOverTask(after) => after | _ => KeepStopped }

  type State = {
    kind: Kind,
    // The workspace's lifecycle as presence.qnt names it; a chat is Ready
    // until it is removed. A move recorded here leaves it as it was.
    presence: P::Presence,
    worktree: bool,
    moving: bool,
    step: Step,
    pending: Pending,
    claim: Holder,
    task: Task,
    // A workspace's creation runs under its `Creation` claim.
    creating: bool,
    // The preparation that runs, 0 for none, whether this daemon run
    // follows it and keeps its end, and the one that ended without its end
    // kept yet.
    preparing: int,
    followed: bool,
    ending: Ending,
    operations: int,
    agent: Run,
    place: Place,
    why: Why,
    // The agent's kept session is the one its conversion saved for the new
    // place or agent tool (`LastSession::converted`, `save_taking`).
    forked: bool,
    // The user's stop ended, and the user has not resumed the agent since.
    userStopped: bool,
  }

  var s: State

  pure val NO_ENDING: Ending = { operation: 0, hookFails: false }

  action init = all {
    s' = {
      kind: Chat, presence: P::Ready, worktree: false, moving: false,
      step: NoConversion, pending: NO_PENDING, claim: Free, task: NoTask,
      creating: false, preparing: 0, followed: false, ending: NO_ENDING, operations: 0,
      agent: Working, place: Checkout, why: NotStopped, forked: false, userStopped: false,
    },
  }

  // The conversion's step and record once `e` is decided and applied
  // (`pending::change`).
  def decided(e: Event): State = {
    val d = decide(s.step, s.pending, e)
    { ...s, step: nextStep(s.step, d), pending: nextPending(s.step, d) }
  }

  def agentRuns: bool = s.agent == Working or s.agent == Idle

  // Whether the agent's turn ended, or it runs no more (`turn_ended`).
  def turnEnded: bool = s.agent != Working

  // ---- A chat becomes a workspace

  // The workspace replaces the chat's record, recording the conversion,
  // before its worktree is made, under the hand-overs
  // (`convert_to_workspace`, `create_converted`).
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

  // The worktree is made and its preparation starts, which the conversion
  // records (`finish_materialization`, `begin_recorded`,
  // `record_preparation`). A retried creation does the same.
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

  // The worktree was not made: the workspace fails and the conversion
  // records the undo in the same transaction (`fail_creation`); the
  // conversion's creation then gives the chat back under the same hold.
  action creationFails = all {
    s.creating,
    P::isPreparing(s.presence) or s.presence == P::Failed,
    val failed = decided(WorktreeFailed)
    s' = { ...failed,
      presence: P::Failed, creating: false,
      task: if (s.task == Creation) Undo else s.task,
    },
  }

  // The undo's step begins under its claim, unless a retry took over from
  // it meanwhile (`undo_failed_worktree`, `begin_step`).
  action undoBegins = all {
    s.task == Undo,
    s.claim == Free,
    s.step != NoConversion,
    if (begins(s.step, s.pending, Proceed, GiveChatBack))
      s' = { ...decided(Proceed), claim: ConversionStep }
    else
      s' = { ...s, task: NoTask },
  }

  // Giving the chat back holds the workspace as being removed, unless a
  // retry took over from the undo since (`hold_given_back`).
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

  // What the creation made goes (`remove_converted_worktree`).
  action giveBackRemovesWorktree = all {
    s.task == Undo,
    s.claim == ConversionStep,
    P::isRemoving(s.presence),
    s.worktree,
    s' = { ...s, worktree: false },
  }

  // The chat gets its record back, which ends the conversion, and its
  // agent runs on as the chat's (`restore_chat`).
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

  // Giving the chat back failed: the workspace returns to its state, the
  // conversion waits for its repair, and the user hears of it
  // (`keep_failed_workspace`).
  def undoFailed: State = {
    { ...decided(UndoFailed), presence: P::released(s.presence), task: NoTask, claim: Free }
  }

  action giveBackFails = all {
    s.task == Undo,
    s.claim == ConversionStep,
    givesBack(s.step),
    s' = undoFailed,
  }

  // ---- The workspace's preparation

  // The preparation ends, readying or failing the workspace; a cancelled
  // one fails it (`prepare`, `fail_preparation`).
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

  // The daemon keeps how the preparation ended, under the hand-overs
  // (`keep_preparation_end`, `record_prepared`).
  action preparationEndKept = all {
    s.ending != NO_ENDING,
    s.task == NoTask,
    s' = { ...decided(PreparationEnded(s.ending)), ending: NO_ENDING },
  }

  // `shoal setup` retries a creation or a setup, which moves the workspace
  // back to preparing; the conversion learns of it in the same transaction
  // (`claim_pending_worktree`, `lifecycle::move_to`).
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

  // ---- The relocation pass

  // A preparation the daemon no longer follows ended long before
  // (`preparation_over`).
  def preparationOver: bool = or {
    s.pending.preparation == 0,
    not(s.followed),
    s.preparing != s.pending.preparation and s.ending.operation != s.pending.preparation,
  }

  // The step that is due, if any (`step_due`, `hand_over_due`): the
  // agent's restart or giving the chat back at once, or a hand-over once
  // the agent's turn ended and a new workspace is ready.
  def due: Effect = if (restarting(s.step)) Restart else match s.step {
    | NoConversion => NoEffect
    | ToWorkspace(w) =>
      if (w == Undoing) GiveChatBack
      else if (s.presence == P::Ready and (w == Prepared or preparationOver) and turnEnded) HandOver
      else NoEffect
    | ToChat(_) => if (turnEnded) HandOver else NoEffect
    | ToAgent(_) => if (turnEnded) HandOver else NoEffect
  }

  // The task that carries out the step a relocation began.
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
    | NoConversion => NoTask
  }

  // The pass reads each conversion no claim carries and begins its step
  // once due, under the hand-overs (`relocate_finished_turns`, `relocate`).
  action relocationBegins = all {
    s.task == NoTask,
    s.claim == Free,
    s.step != NoConversion,
    due != NoEffect,
    begins(s.step, s.pending, Proceed, due),
    val begun = decided(Proceed)
    s' = { ...begun, claim: ConversionStep, task: relocationTask(begun) },
  }

  // A step that fails before the conversion is forgotten is logged and
  // tried again by a later pass (`relocate_to_workspace`).
  action handOverFailsBeforeItsEnd = all {
    s.task != NoTask,
    s.task != Creation and s.task != Undo,
    s.claim == ConversionStep,
    s.step != NoConversion,
    s' = { ...s, task: NoTask, claim: Free },
  }

  // ---- Handing the agent over to the workspace

  def handedOver: bool = s.forked and s.place == Worktree and s.agent == Stopped

  // The agent's session is kept for the worktree, then the agent stops
  // where it ran, or its queued restore goes (`hand_over`).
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

  // The conversion records the agent's restart once it was handed over,
  // or else ends there with its step, the agent staying as the stop that
  // held it keeps it (`pending::handed_over`).
  def recordsRestart(restarts: bool): State = {
    val recorded = decided(HandedOver(restarts))
    if (recorded.step != NoConversion) recorded
    else { ...recorded,
      task: NoTask, claim: Free,
      userStopped: s.userStopped or s.agent == Stopped,
      why: if (s.agent == Stopped) UserStop else s.why,
    }
  }

  // The scope the agent carried there goes, and the conversion records the
  // agent's restart, unless a stop keeps it as it is (`hand_over`,
  // `relocated_chat`).
  action handOverRecordsRestart = all {
    s.claim == ConversionStep,
    s.step == ToWorkspace(HandingOver),
    handsOver(s.task),
    handedOver,
    s' = recordsRestart(afterOf(s.task) != KeepStopped),
  }

  // The agent restarts in the worktree, unless a restore of it waits or
  // runs already, or the user hears why it does not
  // (`restart_handed_over`, `report_failed_relocation`).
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

  // ---- A workspace becomes a chat

  // The agent's turn has yet to end; the conversion records only while
  // the workspace is ready and its agent runs (`remove_worked_worktree`,
  // `record_chat_conversion`).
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

  // `shoal worktree rm` of a stopped agent's worktree records the
  // conversion held, so the chat its hand-off makes keeps the agent
  // stopped (`remove_worked_worktree`, `record_chat_conversion`). A
  // workspace whose agent never ran becomes a chat at once, with no step
  // and no agent to carry on (`remove_worktree_of_agentless`), which this
  // model leaves out.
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

  // The agent's session is kept for the checkout, and the agent restarts
  // there unless a stop held it or a restore of it waits or runs already
  // (`restart_in_chat`).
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

  // The removal failed: the conversion is forgotten, the workspace stays
  // with its agent, and the user hears of it (`report_failed_relocation`).
  // A removal that stopped once the worktree went leaves the workspace
  // failed, for `shoal rm` to finish (`lifecycle::abandoned`).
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

  // ---- The work goes over to another agent tool

  // Recorded only while the agent runs (`convert_agent`,
  // `record_agent_switch`).
  action convertsToAgent = all {
    s.step == NoConversion,
    s.task == NoTask,
    not(s.moving),
    s.presence == P::Ready,
    agentRuns,
    s' = { ...s, step: ToAgent(Waiting), pending: NO_PENDING },
  }

  // The new tool is saved as the space's last session in the transaction
  // that stops the leaving agent's (`save_taking`).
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

  // The conversion records the new tool's start, or ends when a stop held
  // it (`hand_off`).
  action switchRecordsRestart = all {
    s.claim == ConversionStep,
    s.step == ToAgent(HandingOff),
    s.task == SwitchTask,
    s.forked,
    not(agentRuns),
    s' = recordsRestart(true),
  }

  // The new tool starts unless a stop held it or a restore of it waits or
  // runs already (`restart_handed_over`).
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

  // Once the agent's restart ran, the conversion is forgotten
  // (`restart_handed_over`).
  action restartForgets = all {
    s.claim == ConversionStep,
    s.task == Forgetting,
    s' = { ...s, step: NoConversion, pending: NO_PENDING, task: NoTask, claim: Free },
  }

  // ---- What arrives between the steps

  // `shoal stop` holds a conversion that waits for a turn, and hands the
  // agent of a chat that became a workspace over in whatever step it
  // finds, unless a step holds the claim; it then stops what still runs
  // (`stop_converting_agent`, `settle_for_stop`, `stop_and_keep`).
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
    // The stop records its hold first, so a hand-over a restart cut off
    // still keeps the agent stopped (`hold_converting_agent`).
    val handingOver = decide(held.step, held.pending, Proceed)
    if (handsOver)
      s' = { ...held,
        step: nextStep(held.step, handingOver), pending: nextPending(held.step, handingOver),
        claim: ConversionStep, task: HandOverTask(KeepStopped),
      }
    else
      s' = { ...held, agent: Stopped, why: UserStop, userStopped: true },
  }

  // `shoal resume` queues a stopped agent's restore, once the user's stop
  // returned and while no removal holds the space (`reserve_space`).
  action userResumes = all {
    s.agent == Stopped,
    not(P::isRemoving(s.presence)),
    s.task != HandOverTask(KeepStopped),
    s' = { ...s, agent: Queued, why: NotStopped, userStopped: false },
  }

  // The agent queue admits an agent only while its space converts nothing,
  // or only the agent's restart remains, and the space can run it
  // (`admit_agent`, `ensure_takes_agents`).
  action agentAdmitted = all {
    s.agent == Queued,
    s.step == NoConversion or restarting(s.step),
    not(s.moving),
    s.kind == Chat or s.presence == P::Ready,
    s' = { ...s, agent: Working, forked: false },
  }

  action turnEnds = all {
    s.agent == Working,
    s' = { ...s, agent: Idle },
  }

  action turnStarts = all {
    s.agent == Idle,
    s' = { ...s, agent: Working },
  }

  // `shoal rm` hands the agent of a chat that became the workspace over,
  // then removes the space with what is converting
  // (`hand_over_before_removal`, `remove_space`).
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

  // A move's worker takes the space's step once its agent's turn ended,
  // and stops its agent, which hands nothing over while it holds the claim
  // (`claim_move`, `prepare_moving`).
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

  // After a restart, the daemon finishes the move no claim carries
  // (`finish_interrupted_moves`).
  action moveSweeps = all {
    s.moving,
    s.claim == Free,
    s.task == NoTask,
    s' = { ...s, claim: MoveWorker },
  }

  // The destination has the space, which ends here with what converts
  // (`end_moved_space`).
  action moveEnds = all {
    s.claim == MoveWorker,
    s' = { ...s,
      moving: false, claim: Free, presence: P::Removed, worktree: false,
      step: NoConversion, pending: NO_PENDING,
      agent: Away, why: NotStopped, userStopped: false, ending: NO_ENDING,
    },
  }

  // The space stays here, and the agents the move stopped restore
  // (`stays_here`).
  action moveStays = all {
    s.claim == MoveWorker,
    s' = { ...s,
      moving: false, claim: Free,
      agent: if (s.agent == Stopped and s.why == MoveStop) Queued else s.agent,
      why: if (s.agent == Stopped and s.why == MoveStop) NotStopped else s.why,
    },
  }

  // The daemon restarts: the claims of its earlier run go, nothing holds
  // the hand-overs, the preparation it followed goes on unfollowed, and a
  // workspace a lifecycle operation held as being removed fails. Agents
  // run on in their wrappers.
  action daemonRestarts = all {
    s' = { ...s,
      claim: Free, task: NoTask, creating: false,
      followed: false, ending: NO_ENDING,
      presence: if (P::isRemoving(s.presence)) P::Failed else s.presence,
    },
  }

  // ---- Every event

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

  // ---- Rules that hold in every state

  // The space is one kind or the other, never between: a chat holds no
  // worktree, and a conversion stands only on the kind it converts from
  // or into.
  val aChatHasNoWorktree = s.kind == Chat implies not(s.worktree)

  val aConversionMatchesTheKind = match s.step {
    | ToWorkspace(_) => s.kind == Workspace
    | ToChat(h) => if (h == Restarting) s.kind == Chat else s.kind == Workspace
    | _ => true
  }

  // A workspace without its worktree waits for `shoal setup` or for its
  // removal, as one whose creation failed.
  val aWorkspaceWithoutWorktreeWaitsForRepair =
    s.kind == Workspace and not(s.worktree) and P::isLive(s.presence) and not(s.creating)
      implies (s.presence == P::Failed or P::isPreparing(s.presence) or P::isRemoving(s.presence))

  // Once its agent was handed over, the space's one agent runs where the
  // space now is.
  val theAgentRunsWhereTheSpaceIs =
    agentRuns and (s.step == NoConversion or restarting(s.step))
      implies ((s.place == Worktree) == (s.kind == Workspace))

  // A conversion leaves no agent stopped on its own: once it is over, an
  // agent it stopped has restarted or is queued to, unless a stop held it
  // or the user heard why it did not.
  val aConversionStrandsNoAgent =
    s.step == NoConversion and s.task == NoTask and s.agent == Stopped
      implies s.why != ConversionStop

  // Only the user's resume undoes the user's stop.
  val aUserStopStands = s.userStopped implies not(agentRuns or s.agent == Queued)

  val invariants = and {
    aChatHasNoWorktree,
    aConversionMatchesTheKind,
    aWorkspaceWithoutWorktreeWaitsForRepair,
    theAgentRunsWhereTheSpaceIs,
    aConversionStrandsNoAgent,
    aUserStopStands,
  }

  // ---- Scenarios: each race docs/design/spaces.md names

  // The way to a chat's conversion that made its worktree.
  action prepared = init
    .then(turnEnds)
    .then(convertsToWorkspace)
    .then(creationMakesWorktree)

  // A chat becomes a workspace, and its agent restarts in the worktree
  // once its turn ended and the workspace is ready.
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

  // A worktree that cannot be made gives the chat back, whose agent runs
  // on there.
  run aFailedWorktreeGivesTheChatBackTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails)
      .expect(s.step == ToWorkspace(Undoing) and s.task == Undo)
      .then(undoBegins)
      .then(giveBackHolds)
      .then(giveBackRestoresChat)
      .expect(s.kind == Chat and s.step == NoConversion and s.agent == Working and s.place == Checkout)

  // A retried creation takes over from a recorded undo, which then gives
  // nothing back, and the conversion waits for the workspace's repair.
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

  // An undo that fails leaves the workspace, failed, and the conversion
  // waits for its repair instead of turning back.
  run aFailedUndoWaitsForRepairTest =
    init
      .then(convertsToWorkspace)
      .then(creationFails)
      .then(undoBegins)
      .then(giveBackHolds)
      .then(giveBackFails)
      .expect(s.kind == Workspace and s.presence == P::Failed and s.step == ToWorkspace(Repairing))

  // A restart during the undo leaves it recorded, and the relocation pass
  // gives the chat back.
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

  // A cancelled preparation fails the workspace, and the agent moves once
  // a retried setup readies it.
  run aCancelledSetupWaitsForTheRepairTest =
    prepared
      .then(preparationEnds(true, false))
      .then(preparationEndKept)
      .expect(s.presence == P::Failed and due == NoEffect)
      .then(setupRetried)
      .then(preparationEnds(false, false))
      .expect(due == HandOver)

  // A failed post-setup hook leaves the agent stopped in the workspace,
  // and the user hears of it.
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

  // A stop hands the agent over in whatever step it finds, even before
  // the preparation ended, and leaves it stopped for `shoal resume`.
  run aStopHandsTheAgentOverWhileItPreparesTest =
    init
      .then(convertsToWorkspace)
      .then(creationMakesWorktree)
      .then(userStops)
      .then(handOverStopsAgent)
      .then(handOverRecordsRestart)
      .expect(s.step == NoConversion and s.agent == Stopped and s.place == Worktree
        and s.why == UserStop and s.forked)

  // A workspace becomes a chat, and its agent restarts in the checkout.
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

  // `shoal worktree rm` of a stopped agent's worktree: the chat keeps the
  // agent stopped in the checkout until the user resumes it.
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

  // A workspace whose agent's turn ended, which becomes a chat while a
  // move's worker holds it.
  action movingWhileItConverts = init
    .then(all { s' = { ...s, kind: Workspace, presence: P::Ready, worktree: true, place: Worktree } })
    .then(convertsToChat)
    .then(turnEnds)
    .then(moveTakes)

  // A move's worker and a conversion's step exclude each other: no step
  // begins while the move holds the space.
  run aMoveHoldsTheConversionsStepTest =
    movingWhileItConverts
      .expect(due == HandOver and s.claim == MoveWorker)
      .then(relocationBegins)
      .fail()

  // Once the space stays here, the conversion's step begins.
  run aConversionGoesOnOnceTheMoveLetsGoTest =
    movingWhileItConverts
      .then(moveStays)
      .then(relocationBegins)
      .expect(s.claim == ConversionStep and s.step == ToChat(HandingOff))

  // A stop while a move's worker holds a chat that becomes a workspace
  // cannot hand its agent over, so it holds the conversion, whose hand-over
  // once the space stays here leaves the agent stopped.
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

  // The way to a switch that saved the new tool and recorded its start.
  action switchRecorded = init
    .then(convertsToAgent)
    .then(turnEnds)
    .then(relocationBegins)
    .then(switchSavesTool)
    .then(switchRecordsRestart)

  // A daemon restart once the switch recorded the new tool's start, before
  // it queued it, leaves the conversion at its restart, and the relocation
  // pass starts the new tool.
  run aRestartRepeatsTheAgentsRestartTest =
    switchRecorded
      .then(daemonRestarts)
      .expect(s.step == ToAgent(Restarting) and s.agent == Stopped and s.why == ConversionStop)
      .then(relocationBegins)
      .then(switchEnds)
      .then(restartForgets)
      .expect(s.step == NoConversion and s.agent == Queued and s.why == NotStopped)

  // A daemon restart once the switch queued the new tool's start, before it
  // forgot the conversion, starts no second agent: the relocation pass only
  // forgets it.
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
}
