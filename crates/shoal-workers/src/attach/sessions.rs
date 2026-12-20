//! Choosing the session an attach shows, once the agent there runs.
use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{AgentMove, Located};
use shoal_selectors::Selector;

use super::{Attaching, Target};
use crate::{
    client::connection::CommandPaths,
    model::{AgentResume, ResumeOutcome},
    sessions::{Origin, OriginExt as _},
    terminal::Session,
};
use shoal_protocol::space_names::SpaceSelector;

/// An attach's steps for a caller that does its own way what `attaching`
/// does, calling the daemon at `paths`.
pub(super) struct Steps<'a, A> {
    pub paths: &'a CommandPaths,
    /// The environment of the process that attaches.
    pub env: &'a crate::env::Environment,
    pub attaching: &'a A,
}

impl<A: Attaching> Steps<'_, A> {
    /// The session an attach first shows, as [`Self::awake_session`] takes
    /// it, else, while a move takes the space and no session shows its
    /// agent, where the agent runs once the move ends, as
    /// [`Self::moved_session`] follows it.
    pub async fn first_session(
        &self,
        target: Target,
        named: Option<String>,
        sessions: Vec<Session>,
    ) -> Result<Moved> {
        let shows_agent = sessions.iter().any(|session| session.agent.is_some());
        if shows_agent || target.agent_move(self.paths).await? != AgentMove::Away {
            let (target, session) = self.awake_session(target, named, sessions).await?;
            return Ok(Moved::Here(target, Box::new(session)));
        }
        let (name, number) = (target.name().clone(), Selector::from(target.number()));
        let moved = self.moved_session(target).await?;
        moved.with_context(|| {
            format!("{name} stayed here after its move; shoal attach {number} attaches once its agent runs")
        })
    }

    /// The session of `target` that `named` names, its only one or one
    /// picked, taken once the agent there runs. With no session named and
    /// none showing an agent, an agent that sleeps wakes first, and a
    /// stopped one when no session is left to attach to; a session where
    /// Shoal stopped the agent wakes it.
    pub async fn awake_session(
        &self,
        target: Target,
        named: Option<String>,
        sessions: Vec<Session>,
    ) -> Result<(Target, Session)> {
        let shows_agent = sessions.iter().any(|session| session.agent.is_some());
        if named.is_none() && !shows_agent && self.wake(&target, sessions.is_empty()).await? {
            return self.awaited(target, None).await;
        }
        let chosen = self.chosen(&target, named, &sessions).await?.clone();
        let (Some(execution), Some(protection)) = (&chosen.execution, &chosen.stopped) else {
            return Ok((target, chosen));
        };
        if !self.resume_stopped(execution).await? {
            bail!("{}", target.stopped_agent(protection));
        }
        self.awaited(target, Some(execution)).await
    }

    /// Show the conversation of `target`'s agent, which runs over ACP,
    /// starting the restore an agent that sleeps waits for. The view waits
    /// for the agent's session itself, as for one a launch is starting.
    pub async fn show_conversation(&self, target: &Target) -> Result<()> {
        self.start_restore(target.id()).await?;
        super::conversation::show(self.paths, target, self.attaching).await
    }

    /// The one of `target`'s `sessions` that `named` names, else the only
    /// one [`offered`] offers, or one picked among them.
    async fn chosen<'s>(
        &self,
        target: &Target,
        named: Option<String>,
        sessions: &'s [Session],
    ) -> Result<&'s Session> {
        if let Some(name) = named {
            return sessions
                .iter()
                .find(|session| session.name == name)
                .with_context(|| format!("{} has no session {name}", target.name()));
        }
        match offered(sessions).as_slice() {
            [] => bail!(
                "{}",
                target.without_sessions(&target.settings(self.paths).await?)
            ),
            [only] => Ok(only),
            several => self.attaching.pick_session(several),
        }
    }

    /// Wake `target`'s agent at once, whatever the agent limits and the queue's
    /// rank. Starts the restore that waits for it, as for an agent that sleeps.
    /// Waits for the agent a launch is starting there, even where a place
    /// opened for it has a session already: the place a chat's agent nests
    /// its session in is recorded before that session. When it has no
    /// session, which `stopped` says, resumes its stopped agent now. Returns
    /// whether it woke one.
    async fn wake(&self, target: &Target, stopped: bool) -> Result<bool> {
        if self.resume_space(target.id()).await? {
            return Ok(true);
        }
        if self.await_launch(target.id()).await? {
            return Ok(true);
        }
        if !stopped {
            return Ok(false);
        }
        self.resume_now(target).await
    }

    /// Resume `target`'s agent at once, as `shoal resume --now` does, and
    /// wait for the restore or launch it starts through the queue; whether
    /// it had one to resume.
    async fn resume_now(&self, target: &Target) -> Result<bool> {
        let resume = AgentResume {
            now: true,
            alone: true,
            env: crate::terminal::start_environment(self.env),
            ..AgentResume::default()
        };
        let request = crate::client::agents::resume(SpaceSelector::id(target.id()), resume);
        let outcome = request.send(self.paths).await?;
        self.report_commands(target, &outcome);
        if !resumed(&outcome) {
            return Ok(false);
        }
        // A restore whose agent registered already left the queue, which
        // `awaited` finds running.
        self.resume_space(target.id()).await?;
        Ok(true)
    }

    /// Tell the user of the stopped commands of `target` that its resume's
    /// `outcome` gives back, which no agent receives.
    fn report_commands(&self, target: &Target, outcome: &ResumeOutcome) {
        let (ResumeOutcome::Queued { commands, .. } | ResumeOutcome::Commands { commands }) =
            outcome
        else {
            return;
        };
        if !commands.is_empty() {
            let space = (target.number(), target.name());
            self.attaching.stopped_commands(space, commands);
        }
    }

    /// Where `target`'s agent runs once the session this terminal showed
    /// ended, as a conversion or a move takes the agent elsewhere: its
    /// session here once it runs, starting the restore a conversion queued
    /// at once, as for an agent that sleeps, or the joined machine a move
    /// took the space to. `None` once nothing takes it elsewhere, as when it
    /// exited or a stop or a failure left it for `shoal resume`.
    pub async fn moved_session(&self, target: Target) -> Result<Option<Moved>> {
        let (id, name, number) = (target.id().clone(), target.name().clone(), target.number());
        let attach = format!("shoal attach {}", Selector::from(number));
        let deadline = tokio::time::Instant::now() + super::WAIT;
        let mut gone_since = None;
        let mut away = false;
        let mut told = false;
        loop {
            let found = self.found(&id).await?;
            away |= found.goes_away();
            match next(found, away) {
                Next::Show(target, session) => return Ok(Some(Moved::Here(target, session))),
                Next::Follow(machine) => {
                    eprintln!("shoal: {name} moved to machine {machine}; attaching there");
                    return Ok(Some(Moved::Elsewhere { machine }));
                }
                Next::Restore { target, or_end } => {
                    if self.resume_space(&id).await? {
                        let (target, session) = self.awaited(target, None).await?;
                        return Ok(Some(Moved::Here(target, Box::new(session))));
                    }
                    if or_end {
                        return Ok(None);
                    }
                }
                Next::Wait { gone: false } => gone_since = None,
                Next::Wait { gone: true } => {
                    let since = gone_since.get_or_insert_with(tokio::time::Instant::now);
                    ensure!(
                        since.elapsed() < LISTING_WAIT,
                        "{name} left this machine, and no machine of the network runs it; \
                         {attach} on the machine it moved to attaches to it"
                    );
                }
                Next::End => return Ok(None),
            }
            if !std::mem::replace(&mut told, true) {
                let place = if away {
                    "another machine"
                } else {
                    "its new place"
                };
                eprintln!("shoal: {name} moves to {place}; attaching there once its agent runs");
            }
            ensure!(
                tokio::time::Instant::now() < deadline,
                "{name} has no agent session after {} seconds; {attach} attaches once it has one",
                super::WAIT.as_secs(),
            );
            tokio::time::sleep(super::POLL).await;
        }
    }

    /// Where the space `id` runs now, with its agent's session when it runs
    /// here.
    async fn found(&self, id: &SpaceId) -> Result<Found<Target>> {
        if let Some(away) = self.found_away(id).await? {
            return Ok(away);
        }
        match self.found_here(id).await {
            Ok(found) => Ok(found),
            // The hub refuses this machine's reads of a space that left it
            // meanwhile.
            Err(error) => self.found_away(id).await?.ok_or(error),
        }
    }

    /// Where the space `id` runs when not here.
    async fn found_away(&self, id: &SpaceId) -> Result<Option<Found<Target>>> {
        let located = crate::client::spaces::locate(self.paths, SpaceSelector::id(id)).await;
        match located {
            Ok(Located::Here(_)) => Ok(None),
            Ok(Located::Elsewhere { machine, .. }) => Ok(Some(Found::Elsewhere(machine.name))),
            Err(error) if crate::client::connection::not_found(&error) => Ok(Some(Found::Gone)),
            Err(error) => Err(error),
        }
    }

    /// The space `id`, which runs here, with its agent's session when one
    /// runs.
    async fn found_here(&self, id: &SpaceId) -> Result<Found<Target>> {
        let target = Target::by_id(self.paths, id.clone()).await?;
        let session = agent_session(target.sessions(self.paths).await?, None).map(Box::new);
        let agent_move = target.agent_move(self.paths).await?;
        Ok(Found::Here {
            target,
            session,
            agent_move,
        })
    }

    /// `target`, read again, with the session its agent, only `execution`
    /// when given, runs in once it does.
    async fn awaited(
        &self,
        target: Target,
        execution: Option<&ExecutionId>,
    ) -> Result<(Target, Session)> {
        let deadline = tokio::time::Instant::now() + super::WAIT;
        let id = target.id().clone();
        loop {
            let target = Target::by_id(self.paths, id.clone()).await?;
            if let Some(session) = agent_session(target.sessions(self.paths).await?, execution) {
                return Ok((target, session));
            }
            ensure!(
                tokio::time::Instant::now() < deadline,
                "{} has no agent session after {} seconds; shoal attach {} attaches once it has one",
                target.name(),
                super::WAIT.as_secs(),
                Selector::from(target.number())
            );
            tokio::time::sleep(super::POLL).await;
        }
    }
}

/// How long an attach waits for the hub to list a space that left this
/// machine on the machine it moved to.
const LISTING_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Where an agent whose session ended runs next.
pub(super) enum Moved {
    /// In this session here.
    Here(Target, Box<Session>),
    /// On the joined machine `machine`, which a move took its space to.
    Elsewhere { machine: String },
}

/// Where a space whose agent's session ended runs now.
enum Found<T> {
    /// On the other joined machine of this name.
    Elsewhere(String),
    /// Neither here nor on any machine the hub lists.
    Gone,
    /// Here, as `target`, with its agent's `session` when one runs.
    Here {
        target: T,
        session: Option<Box<Session>>,
        agent_move: AgentMove,
    },
}

impl<T> Found<T> {
    fn goes_away(&self) -> bool {
        matches!(
            self,
            Self::Here {
                agent_move: AgentMove::Away,
                ..
            }
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Next<T> {
    Show(T, Box<Session>),
    Follow(String),
    /// Start the queued restore of the agent here, else wait, or end when
    /// `or_end`.
    Restore {
        target: T,
        or_end: bool,
    },
    /// Look again; `gone` while no machine runs the space.
    Wait {
        gone: bool,
    },
    End,
}

/// What an attach does once it `found` where the space runs, `away` once a
/// move took the space away from this machine: a move that failed leaves
/// the space here, where the attach brings its agent back, and one that
/// went ahead leaves it gone until the hub lists it where it went.
fn next<T>(found: Found<T>, away: bool) -> Next<T> {
    match found {
        Found::Elsewhere(machine) => Next::Follow(machine),
        Found::Gone if away => Next::Wait { gone: true },
        Found::Gone => Next::End,
        Found::Here {
            target,
            session: Some(session),
            ..
        } => Next::Show(target, session),
        Found::Here {
            target, agent_move, ..
        } => match agent_move {
            AgentMove::Away => Next::Wait { gone: false },
            AgentMove::Conversion => Next::Restore {
                target,
                or_end: false,
            },
            AgentMove::None if away => Next::Restore {
                target,
                or_end: true,
            },
            AgentMove::None => Next::End,
        },
    }
}

/// Whether a resume started an agent, as its `outcome` says: stopped
/// commands alone start none.
fn resumed(outcome: &ResumeOutcome) -> bool {
    match outcome {
        ResumeOutcome::Continued { .. } | ResumeOutcome::Queued { .. } => true,
        ResumeOutcome::Commands { .. } | ResumeOutcome::Pooled | ResumeOutcome::Nothing { .. } => {
            false
        }
    }
}

/// `target`'s session at `place`, as an attach that lost its connection
/// finds it again, without waking or restoring its agent.
pub(super) async fn session_again(
    paths: &CommandPaths,
    target: Target,
    place: &Origin,
) -> Result<(Target, Session)> {
    let sessions = target.sessions(paths).await?;
    let found = sessions
        .into_iter()
        .find(|session| session.place.same_place(place));
    let Some(session) = found else {
        bail!("{}'s session is gone", target.name());
    };
    if let Some(protection) = &session.stopped {
        bail!("{}", target.stopped_agent(protection));
    }
    Ok((target, session))
}

/// The ones of `sessions` an attach that names none offers: those where the
/// daemon recorded an agent, when any is, rather than a place such as one an
/// earlier run of the agent left, else every one.
pub(super) fn offered(sessions: &[Session]) -> Vec<&Session> {
    let agents: Vec<_> = (sessions.iter())
        .filter(|session| session.agent.is_some())
        .collect();
    match agents.is_empty() {
        true => sessions.iter().collect(),
        false => agents,
    }
}

/// The one of `sessions` where an agent runs that Shoal has not stopped,
/// only `execution`'s when given, since a host may give the places of
/// several agents one name.
pub(super) fn agent_session(
    sessions: Vec<Session>,
    execution: Option<&ExecutionId>,
) -> Option<Session> {
    sessions.into_iter().find(|session| {
        session.agent.is_some()
            && session.stopped.is_none()
            && execution.is_none_or(|execution| session.execution.as_ref() == Some(execution))
    })
}

#[cfg(test)]
mod tests;
