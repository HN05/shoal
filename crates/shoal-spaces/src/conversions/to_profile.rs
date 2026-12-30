//! Shoal's own switch of a space's agent to another profile when its own
//! runs out: a profile of the same harness resumes the agent's session,
//! and another harness takes the work over as `shoal convert --agent`
//! hands it. No caller asks for it, so it influences no reviewer.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use shoal_core::agent_tiers::Continues;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::integrations::IntegrationKind;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transcripts::{self, AgentEnvironment, Environments, SpaceSessions};

use super::handoff;
use crate::Spaces;
use crate::agent::Agent;
use crate::config::Effective;
use crate::daemon::Daemon;
use crate::protocol::AgentChange;

/// Where the profile a switch goes to keeps its sessions, and where the
/// agent's current session is.
struct SessionMove {
    session: AgentSessionId,
    integration: IntegrationKind,
    target: PathBuf,
}

impl Spaces {
    /// Continue the agent of the space `id` on profile `to`, as `continues`
    /// says, telling a new session `note`.
    pub async fn switch_profile(
        &self,
        daemon: &dyn Daemon,
        id: &shoal_ids::space_ids::SpaceId,
        (to, continues): (Agent, Continues),
        note: String,
    ) -> Result<()> {
        let space = self.space(&SpaceSelector::id(id)).await?;
        self.ensure_not_converting(&space.id, &space.name).await?;
        let mode = (space.mode.clone()).unwrap_or_else(|| super::to_agent::default_mode(&space));
        let settings = (daemon.settings())
            .space_settings_with_templates(&space, None)
            .await?;
        let change = AgentChange {
            note: Some(note),
            ..AgentChange::default()
        };
        let inherited = self.config.inherited();
        let mut taking = super::to_agent::taking(
            space.narrowing,
            (&settings, inherited),
            to.clone(),
            mode,
            change,
        )?;
        if continues == Continues::Resumes {
            let sessions = self.space_sessions(daemon, &SpaceSelector::id(id)).await?;
            let moved = self.session_move(&settings, &sessions, &to)?;
            let session = self.copy_session_to(&sessions, moved).await?;
            taking.continues = Some(handoff::Continues::Resumes(session));
        }
        self.switch_agent(daemon, &space, taking).await.map(drop)
    }

    /// The current session of `sessions` and where profile `to` of its
    /// harness looks for it under `settings`.
    fn session_move(
        &self,
        settings: &Effective,
        sessions: &SpaceSessions,
        to: &Agent,
    ) -> Result<SessionMove> {
        let current = (sessions.sessions.iter())
            .find(|reported| reported.current)
            .or(sessions.sessions.first())
            .context("the agent reported no session to resume")?;
        let integration = settings.integration(to);
        let store = transcripts::store(integration)
            .with_context(|| format!("Shoal does not know where {to} keeps its sessions"))?;
        let home = &self.paths.home;
        let mut configured = BTreeMap::<String, OsString>::new();
        settings.launch(to).environment.layer(&mut configured, home);
        let environment = AgentEnvironment::new(home, &configured, self.config.inherited());
        Ok(SessionMove {
            session: current.session.clone(),
            integration,
            target: store.session_dir(&environment)?,
        })
    }

    /// Copy the files of the session `moved` names into its target, where
    /// a resume under the other profile finds it, keeping files there.
    async fn copy_session_to(
        &self,
        sessions: &SpaceSessions,
        moved: SessionMove,
    ) -> Result<AgentSessionId> {
        let environments = Environments::new(
            &self.paths.home,
            &sessions.environments,
            self.config.inherited(),
        );
        let SessionMove {
            session,
            integration,
            target,
        } = moved;
        let id = session.clone();
        tokio::task::spawn_blocking(move || {
            let store = transcripts::store(integration).context("no session store")?;
            let found = transcripts::find(store, &environments.each(), id.as_str())?
                .context("the session's files are not on this machine")?;
            copy_session_files(found.paths(), &target)
        })
        .await??;
        Ok(session)
    }
}

/// Copy each of `files`, a source path with its path relative to a session
/// directory, under `target`, over an older copy. Two profiles may share a
/// directory, whose files then stay as they are.
fn copy_session_files(
    files: impl Iterator<Item = (PathBuf, PathBuf)>,
    target: &Path,
) -> Result<()> {
    for (source, relative) in files {
        let destination = target.join(&relative);
        if same_file(&source, &destination) {
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&source, &destination)
            .with_context(|| format!("copy {} to {}", source.display(), destination.display()))?;
    }
    Ok(())
}

fn same_file(one: &Path, other: &Path) -> bool {
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
