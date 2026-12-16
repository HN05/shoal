//! Replays the traces of `specs/completion.qnt` against a temporary daemon,
//! as `docs/design/states.md#replaying-completion-through-the-daemon` says.
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result, bail};
use futures_util::{FutureExt, future::LocalBoxFuture};
use shoal_core::test_support::replay::{AwaitedAction, AwaitedReplay, Picks};
use shoal_daemon_base::blockers::{Lookup, Lookups};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    assignments::Done,
    files::Attacher,
    model::{HoldPlacer, Space},
    progress::{Blocker, ProgressChange},
    references::WrittenIn,
    space_names::SpaceSelector,
    space_state::{AgentStage, Claim, Presence, StartKind},
    state::{AgentState, BlockerKind},
    threads::{
        CloseCause, Outcome, OutcomeKind, Resolving, ThreadKind, ThreadNumber, ThreadOpening,
    },
};

use crate::daemon::{
    Manager,
    scope::Caller,
    test_support::{caller_in, configure, manager, recorded_chat, repository, workspace_below},
};

mod spec;

use spec::{COMPLETING, Observed, SPACES, Spec};

const HOLD: &str = "replay";

pub fn replay() -> AwaitedReplay<Code, Spec> {
    AwaitedReplay::new(start, observe, actions())
}

pub fn actions() -> [(&'static str, AwaitedAction<Code>); 9] {
    [
        ("init", init),
        ("hold", hold),
        ("release", release),
        ("blockerAdded", blocker_added),
        ("blockersClear", blockers_clear),
        ("threadOpens", thread_opens),
        ("threadAnswered", thread_answered),
        ("done", done),
        ("undoDone", undo_done),
    ]
}

/// A temporary daemon, with the daemon's space of each space of the model
/// and the threads each opened.
pub struct Code {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    repository: crate::model::Repository,
    spaces: BTreeMap<String, SpaceId>,
    threads: BTreeMap<String, Vec<ThreadNumber>>,
}

impl Code {
    fn space(&self, picks: &Picks) -> Result<(String, SpaceId)> {
        let name: String = picks.get("s")?;
        let id = (self.spaces.get(&name)).with_context(|| format!("no space `{name}`"))?;
        Ok((name, id.clone()))
    }

    /// Each space's blocker is a PR of its own, so clearing one leaves the
    /// other's.
    fn blocker(name: &str) -> String {
        format!("https://github.com/team/{name}/pull/1")
    }
}

fn start() -> LocalBoxFuture<'static, Result<Code>> {
    async {
        let (root, manager) = manager().await;
        // The model's completion asks for cleanup only with `--cleanup`, and
        // makes cleanup a later event of its own, so the grace period
        // outlasts the trace.
        let config = "[cleanup]\ngrace_minutes = 1440\n\n[cleanup.done]\nenabled = false\n";
        configure(&manager, config).await;
        let checkout = repository(root.path(), "repo");
        let repository = (manager.repositories)
            .register(
                checkout.to_str().context("a temporary path")?.into(),
                None,
                None,
            )
            .await?;
        Ok(Code {
            _root: root,
            manager,
            repository,
            spaces: BTreeMap::new(),
            threads: BTreeMap::new(),
        })
    }
    .boxed_local()
}

/// The lead chat and the workspace below it, recorded without agents.
fn init<'a>(code: &'a mut Code, _: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (manager, repository) = (&code.manager, Some(&code.repository));
        let lead = recorded_chat(
            manager,
            "lead",
            "chat",
            repository,
            None,
            Default::default(),
        )
        .await;
        let work = workspace_below(manager, &code.repository, "work", &lead.id, None).await;
        code.spaces.insert("lead".into(), lead.id);
        code.spaces.insert("work".into(), work.id);
        Ok(())
    }
    .boxed_local()
}

fn hold<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (_, id) = code.space(picks)?;
        let selector = SpaceSelector::id(&id);
        let held = (code.manager.spaces).acquire_hold(
            &*code.manager,
            &selector,
            HOLD.into(),
            None,
            HoldPlacer::User,
        );
        held.await?;
        Ok(())
    }
    .boxed_local()
}

fn release<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (_, id) = code.space(picks)?;
        (code.manager.spaces)
            .release_hold_as(
                &*code.manager,
                Caller::root(),
                &SpaceSelector::id(&id),
                HOLD.into(),
            )
            .await
    }
    .boxed_local()
}

/// The space's agent records the blocker, as `shoal progress --add-blocker`
/// asks.
fn blocker_added<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (name, id) = code.space(picks)?;
        let change = ProgressChange::AddBlocker {
            blocker: Blocker::Pr(Code::blocker(&name).parse()?),
            step: None,
            reason: "Needs the API".into(),
        };
        let selector = SpaceSelector::id(&id);
        let reported =
            (code.manager.spaces).report_progress(&*code.manager, &id, &selector, change);
        reported.await?;
        Ok(())
    }
    .boxed_local()
}

/// The blocker's PR merges, as the blocker pass finds it.
fn blockers_clear<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (name, _) = code.space(picks)?;
        let merged = Lookup::Cleared("it merged".into());
        let lookups: Lookups = [((BlockerKind::Pr, Code::blocker(&name)), merged)].into();
        let cleared = (code.manager.spaces).clear_progress_blockers(&*code.manager, &lookups);
        if cleared.await?.is_empty() {
            bail!("no blocker of `{name}` cleared");
        }
        Ok(())
    }
    .boxed_local()
}

/// The space's agent asks its coordinator, here the user.
fn thread_opens<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (name, id) = code.space(picks)?;
        let opening = ThreadOpening {
            body: Some("Which database?".into()),
            ..ThreadOpening::named("Database")
        };
        let caller = caller_in(&SpaceSelector::id(&id));
        let kind = Some(ThreadKind::Question);
        let opened = (code.manager.coordination).open_thread(
            &*code.manager,
            &caller,
            opening,
            kind,
            None,
            &WrittenIn::HERE,
        );
        let number = ThreadNumber::Full(opened.await?.number);
        code.threads.entry(name).or_default().push(number);
        Ok(())
    }
    .boxed_local()
}

/// The space resolves every thread it opened that waits, as answered: the
/// model keeps one flag for the space's waiting threads.
fn thread_answered<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (name, id) = code.space(picks)?;
        let caller = caller_in(&SpaceSelector::id(&id));
        let coordination = &code.manager.coordination;
        for number in code.threads.get(&name).into_iter().flatten() {
            let thread = coordination
                .thread(&*code.manager, &caller, *number)
                .await?;
            if !thread.is_waiting() {
                continue;
            }
            let answered = Resolving {
                outcome: Some(OutcomeKind::Answered),
                ..Resolving::default()
            };
            (coordination.resolve_thread(&*code.manager, &caller, *number, answered)).await?;
        }
        Ok(())
    }
    .boxed_local()
}

fn done<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (_, id) = code.space(picks)?;
        let done = Done {
            cleanup: picks.get("cleanup")?,
            ..Done::default()
        };
        let selector = SpaceSelector::id(&id);
        let marked =
            (code.manager.spaces).mark_space_done(&*code.manager, &selector, done, &Attacher::User);
        marked.await?;
        Ok(())
    }
    .boxed_local()
}

fn undo_done<'a>(code: &'a mut Code, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (_, id) = code.space(picks)?;
        let selector = SpaceSelector::id(&id);
        let undone = (code.manager.spaces).undo_space_done(&*code.manager, &selector);
        undone.await?;
        Ok(())
    }
    .boxed_local()
}

fn observe(code: &Code) -> LocalBoxFuture<'_, Result<Spec>> {
    async move {
        let present = code.manager.spaces.present_spaces(&*code.manager).await?;
        let mut presence: BTreeMap<String, String> = SPACES
            .map(|space| (space.to_owned(), "Absent".to_owned()))
            .into();
        let mut spaces = BTreeMap::new();
        for space in &present {
            let Some((name, _)) = code.spaces.iter().find(|(_, id)| **id == space.id) else {
                bail!("the daemon holds `{}`, which the model lacks", space.name);
            };
            presence.insert(
                name.clone(),
                presence_tag(space.space_state.presence).into(),
            );
            spaces.insert(name.clone(), code.observed(name, space).await?);
        }
        if let Some(missing) = COMPLETING.iter().find(|name| !spaces.contains_key(**name)) {
            bail!("the daemon lost `{missing}`");
        }
        Ok(Spec { presence, spaces })
    }
    .boxed_local()
}

impl Code {
    async fn observed(&self, name: &str, space: &Space) -> Result<Observed> {
        let state = &space.space_state;
        Ok(Observed {
            agent: agent_tag(&state.agent).into(),
            done: state.work.done.as_ref().map(|done| done.cleanup),
            blocked: state.work.blocked,
            held: state.retention.contains(&Claim::Held),
            waiting_thread: state.retention.contains(&Claim::WaitingThread),
            closed_by_done: self.closed_by_done(name).await?,
        })
    }

    /// Whether completion closed a thread the space opened, read from the
    /// thread's resolution.
    async fn closed_by_done(&self, name: &str) -> Result<bool> {
        let completion = Outcome::Closed {
            cause: CloseCause::Completion,
        };
        for number in self.threads.get(name).into_iter().flatten() {
            let coordination = &self.manager.coordination;
            let thread = coordination.thread(&*self.manager, Caller::root(), *number);
            let resolution = thread.await?.resolution;
            if resolution.is_some_and(|resolution| resolution.outcome == completion) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn presence_tag(presence: Presence) -> &'static str {
    match presence {
        Presence::Preparing => "Preparing",
        Presence::Ready => "Ready",
        Presence::Stopping | Presence::Updating | Presence::Reconciling => "Busy",
        Presence::Restoring => "Restoring",
        Presence::Removing => "Removing",
        Presence::Failed => "Failed",
        Presence::Moving { .. } => "Moving",
    }
}

fn agent_tag(agent: &AgentStage) -> &'static str {
    let restore = |start: &StartKind| *start == StartKind::Restore;
    match agent {
        AgentStage::None => "NoAgent",
        AgentStage::Queued { start } if restore(start) => "RestoreQueued",
        AgentStage::Queued { .. } => "LaunchQueued",
        AgentStage::Starting { start } if restore(start) => "RestoreStarting",
        AgentStage::Starting { .. } => "LaunchStarting",
        AgentStage::Failed => "LaunchFailed",
        AgentStage::Running {
            turn: Some(AgentState::Working),
        } => "Working",
        AgentStage::Running {
            turn: Some(AgentState::Waiting),
        } => "Waiting",
        AgentStage::Running { .. } => "Idle",
        AgentStage::Restarting => "Restarting",
        AgentStage::Unknown => "Unknown",
        AgentStage::Asleep { .. } => "Asleep",
        AgentStage::Stopped { .. } => "Stopped",
    }
}

mod tests;
