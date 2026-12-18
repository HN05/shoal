//! A command's edits: the worktree's snapshot when the agent's command
//! starts is the base its edits are diffed against when it ends, and
//! what changed since the agent's last tool call is someone else's. While
//! one of its commands runs, every edit is the agent's.
use crate::{Coordination, daemon::Daemon, scope::Caller};
use std::collections::BTreeSet;

use anyhow::Result;
use shoal_protocol::edits::{Edit, EditAuthor, LeftOut};

use super::{baselines, new_edits, records};
use crate::{git, model::Workspace, time::UnixTime};

impl Coordination {
    /// The command `call` of `workspace`'s agent starts: record what
    /// changed since its last tool call as someone else's, and diff the
    /// command's edits against the worktree now.
    pub(super) async fn command_starts(
        &self,
        workspace: &Workspace,
        call: String,
    ) -> Result<Vec<Edit>> {
        let running = baselines::commands(&self.store.state(), &workspace.id);
        let id = workspace.id.clone();
        let at = UnixTime::now();
        if !running.is_empty() {
            // Another command's base already covers this one.
            (self.store)
                .write(move |tx| baselines::start_command(tx, &id, &call, at))
                .await?;
            return Ok(Vec::new());
        }
        let snapshot = git::changes::snapshot(&workspace.path).await?;
        let others = match self.edit_base(workspace).await? {
            Some(base) => git::changes::changed(&workspace.path, &base, &snapshot).await?,
            None => Vec::new(),
        };
        let tree = snapshot.tree;
        let others = new_edits(others, |_| EditAuthor::Others);
        let (made, outside) = (self.made_in(workspace).await?, self.records.clone());
        (self.store)
            .write(move |tx| {
                let recorded = records::insert(
                    tx,
                    &*outside,
                    &made,
                    &others,
                    super::destination::EditCheck::Local,
                )?;
                baselines::set_base(tx, &id, &tree)?;
                baselines::start_command(tx, &id, &call, at)?;
                Ok(recorded)
            })
            .await
    }

    /// The command `call` of `workspace`'s agent ended: what changed since
    /// the base is its edit, mixed in a file an editor reported the user
    /// edited while it ran. The snapshot's untracked files left out come
    /// with the edits.
    pub(super) async fn command_ends(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        workspace: &Workspace,
        call: String,
    ) -> Result<(Vec<Edit>, LeftOut)> {
        let commands = baselines::commands(&self.store.state(), &workspace.id);
        let base = self.edit_base(workspace).await?;
        let snapshot = git::changes::snapshot(&workspace.path).await?;
        let changed = match &base {
            Some(base) => git::changes::changed(&workspace.path, base, &snapshot).await?,
            None => Vec::new(),
        };
        let git::changes::Snapshot { tree, left_out } = snapshot;
        let edited = self.edited_during(workspace, &commands, &call).await?;
        let edits = new_edits(changed, |path| match edited.contains(path) {
            true => EditAuthor::Mixed,
            false => EditAuthor::Agent,
        });
        let check = self.check_for_edits(daemon, caller, &edits).await;
        let (made, outside) = (self.made_in(workspace).await?, self.records.clone());
        let id = workspace.id.clone();
        let recorded = (self.store).write(move |tx| {
            let recorded = records::insert(tx, &*outside, &made, &edits, check)?;
            baselines::set_base(tx, &id, &tree)?;
            baselines::end_command(tx, &id, &call)?;
            Ok(recorded)
        });
        Ok((recorded.await?, left_out))
    }

    /// Who made what changed in `workspace` since its agent's last tool
    /// call: the agent while one of its commands runs, else someone else.
    pub(super) async fn author_between_calls(&self, workspace: &Workspace) -> Result<EditAuthor> {
        let running = baselines::commands(&self.store.state(), &workspace.id);
        Ok(match running.is_empty() {
            true => EditAuthor::Others,
            false => EditAuthor::Agent,
        })
    }

    /// The paths of `workspace` an editor reported the user edited while
    /// its agent's command `call`, among those that run, `commands`, ran.
    async fn edited_during(
        &self,
        workspace: &Workspace,
        commands: &[(String, UnixTime)],
        call: &str,
    ) -> Result<BTreeSet<String>> {
        let started = (commands.iter())
            .find(|(running, _)| running == call)
            .map_or_else(UnixTime::now, |(_, at)| *at);
        let edited = baselines::edited_since(&self.store.state(), &workspace.id, started);
        Ok(edited.into_iter().collect())
    }
}
