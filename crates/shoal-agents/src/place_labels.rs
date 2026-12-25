//! The labels of the places that show a space. After a rename, a place takes
//! the new label only while it still shows the one Shoal gave it, since
//! another is the user's.
use std::time::Duration;

use anyhow::{Context as _, Result};
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{Execution, Space, Workspace},
    protocol::ItemContext,
    sessions::{HostName, Origin},
    space_names::{SpaceName, SpaceSelector},
};
use shoal_terminal::{Configured, PlaceName, Places};

use crate::{Agents, config::Effective, daemon::Daemon, log};

/// How long a rename's reply waits for the relabeling: an earlier rename's,
/// the issue lookup and every host together.
const RELABEL_LIMIT: Duration = Duration::from_secs(10);

impl Agents {
    /// Relabel the places that show the space `id` once a rename from
    /// `previous` committed. A failure is logged and leaves the old label.
    ///
    /// Renames of one space may arrive here out of order. Each reads the
    /// space's current name under the gate, so the one that finds its own
    /// label on a place leaves the latest name there.
    pub async fn relabel_space_places(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        previous: &SpaceName,
        caller: &Caller,
    ) {
        let relabeled = async {
            let _relabeling = self.gates.lock_place_labels(id).await;
            self.relabel_places(daemon, id, previous, caller).await
        };
        let relabeled = tokio::time::timeout(RELABEL_LIMIT, relabeled).await;
        let relabeled = relabeled.context("the relabeling did not end in time");
        if let Err(error) = relabeled.flatten() {
            log!("relabel the places of space {id}: {error:#}");
        }
    }

    async fn relabel_places(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        previous: &SpaceName,
        caller: &Caller,
    ) -> Result<()> {
        let Some(space) = daemon.spaces().find_space(id).await? else {
            return Ok(());
        };
        let executions = self.space_executions(id).await?;
        let owned = self.owned_places(Some(id.clone())).await?;
        let shown = shown_places(executions, owned.into_iter().map(|(_, place)| place));
        if shown.is_empty() {
            return Ok(());
        }
        let settings = daemon.settings().space_settings(&space).await?;
        for shown in shown_by_host(&settings, shown) {
            let template = shown.template.as_deref();
            match labels(daemon, &space, previous, template, caller).await {
                Ok(labels) => shown.relabel(&labels).await,
                Err(error) => log!("name the {} places of space {id}: {error:#}", shown.host),
            }
        }
        Ok(())
    }
}

/// The places the agents of `executions` run in and those Shoal `owned` for
/// the space, each once. A command's place is the user's.
fn shown_places(
    executions: Vec<Execution>,
    owned: impl IntoIterator<Item = Origin>,
) -> Vec<Origin> {
    let agents = (executions.into_iter()).filter(|execution| execution.agent.is_some());
    let running = agents.filter_map(|execution| execution.origin);
    let mut shown = Vec::new();
    for place in running.chain(owned) {
        if !shown.contains(&place) {
            shown.push(place);
        }
    }
    shown
}

/// The places of one enabled host that names its places.
struct Shown {
    host: HostName,
    names: &'static dyn Places,
    template: Option<String>,
    places: Vec<Origin>,
}

fn shown_by_host(settings: &Effective, shown: Vec<Origin>) -> Vec<Shown> {
    Configured::all(settings)
        .filter(|configured| configured.options.enabled)
        .filter_map(|configured| {
            let host = configured.host.name();
            let names = (configured.host.places()).filter(|places| places.names_places())?;
            let on_host = shown.iter().filter(|place| place.host == host);
            let places: Vec<Origin> = on_host.cloned().collect();
            (!places.is_empty()).then_some(Shown {
                host,
                names,
                template: configured.options.name_template,
                places,
            })
        })
        .collect()
}

impl Shown {
    async fn relabel(&self, labels: &Labels) {
        if labels.new == labels.expected {
            return;
        }
        for place in &self.places {
            let renamed = (self.names).rename_place(place, Some(&labels.expected), &labels.new);
            if let Err(error) = renamed.await {
                log!("relabel the {} place {}: {error:#}", self.host, place.id());
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Labels {
    expected: String,
    new: String,
}

impl Labels {
    fn names(previous: &SpaceName, name: &SpaceName) -> Self {
        Self {
            expected: previous.to_string(),
            new: name.to_string(),
        }
    }

    fn templated(name: &PlaceName, workspace: &Workspace, previous: &SpaceName) -> Self {
        let branch = workspace.branch_or_name();
        Self {
            expected: name.render(branch, previous),
            new: name.render(branch, &workspace.name),
        }
    }
}

/// Only a workspace fills in a `template`. A chat's places take its name.
async fn labels(
    daemon: &dyn Daemon,
    space: &Space,
    previous: &SpaceName,
    template: Option<&str>,
    caller: &Caller,
) -> Result<Labels> {
    let (Some(template), Some(workspace)) = (template, space.to_workspace()) else {
        return Ok(Labels::names(previous, &space.name));
    };
    let name = place_name(daemon, &workspace, template, caller).await?;
    Ok(Labels::templated(&name, &workspace, previous))
}

async fn place_name(
    daemon: &dyn Daemon,
    workspace: &Workspace,
    template: &str,
    caller: &Caller,
) -> Result<PlaceName> {
    let repository = (daemon.repositories())
        .repository(workspace.repository_id())
        .await?;
    let linked = (workspace.links.issue()).filter(|_| PlaceName::names_issue(template));
    let issue = match linked {
        Some(linked) => {
            let context = ItemContext::space(SpaceSelector::id(&workspace.id));
            let input = linked.url.clone().into();
            // Labels keep naming an issue that has closed.
            let closed = true;
            let details = (daemon.links()).issue_details(&context, &input, closed, caller);
            Some(details.await?)
        }
        None => None,
    };
    let issue = (issue.as_ref()).map(|issue| (issue.number.get(), &*issue.title));
    Ok(PlaceName::new(
        Some(template.to_owned()),
        &repository,
        issue,
    ))
}

#[cfg(test)]
mod tests;
