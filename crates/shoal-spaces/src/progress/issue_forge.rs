//! An issue's forge as the account that changes it, with the reads the
//! changes of its blockers share: which dependency names a blocker, what
//! edit a change made, and whether another machine of the hub works it.
use shoal_daemon_base::callers::reach::Question;

use anyhow::{Context as _, Result};
use shoal_forge::items::dependency::DependencyRequests;
use shoal_forge::transport::account::Account;
use shoal_forge::updates::Edited;
use shoal_forge_types::items::{dependency::Dependency, reference::ItemRef};
use shoal_forge_types::{ForgeRepo, numbers::IssueNumber};

use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Caller;
use shoal_protocol::hub::directory::HubView;

/// An issue's forge, as the account its changes act as.
pub(in crate::progress) struct IssueForge {
    pub issue: ItemRef,
    pub number: IssueNumber,
    pub forge: ForgeRepo,
    pub account: Account,
}

impl IssueForge {
    pub(in crate::progress) async fn dependencies(&self) -> Result<Vec<Dependency>> {
        (self.forge.issue_dependencies(&self.account, self.number)).await
    }
}

impl Spaces {
    pub(in crate::progress) async fn issue_forge(
        &self,
        issue: &str,
        account: Account,
    ) -> Result<IssueForge> {
        let issue: ItemRef = issue.parse().context("read the issue's URL")?;
        let forge = self.forges.item_forge(&issue).await?;
        let number = issue.issue()?;
        Ok(IssueForge {
            issue,
            number,
            forge,
            account,
        })
    }
}

/// The edit of the issue of `target` that adding or removing `blocker`
/// just made, under the URL the forge lists it by. A failed read, which
/// only lets watches report it, is logged.
pub(in crate::progress) async fn own_edit(
    target: &IssueForge,
    blocker: &ItemRef,
    added: bool,
) -> Option<Edited> {
    let url = match added {
        false => Ok(Some(blocker.url().to_owned())),
        true => (target.dependencies().await).map(|listed| {
            (listed.iter())
                .find(|listed| blocks(listed, blocker))
                .map(|listed| listed.blocker.url().to_owned())
        }),
    };
    match url {
        Ok(url) => url.map(|url| Edited::dependency(&url, added)),
        Err(error) => {
            crate::log!(
                "the dependency of {} on {blocker} unread: {error:#}",
                target.issue
            );
            None
        }
    }
}

/// Whether a space of another machine of the hub works `issue`; never off
/// a hub. A hub that cannot be reached fails, which keeps the removal
/// queued until it can tell.
pub(in crate::progress) async fn worked_elsewhere(
    daemon: &dyn Daemon,
    issue: &ItemRef,
) -> Result<bool> {
    let view = daemon
        .hub()
        .hub_view(Caller::root(), Question::Control)
        .await?;
    Ok(view.is_some_and(|view| works_elsewhere(&view, issue)))
}

/// Whether a space of another machine than this one works `issue`, as
/// `view` of the hub's directory lists the spaces.
pub(super) fn works_elsewhere(view: &HubView, issue: &ItemRef) -> bool {
    let identity = issue.identity();
    (view.directory.spaces.iter())
        .filter(|listed| listed.machine != view.machine)
        .flat_map(|listed| listed.space.worked_issues())
        .any(|worked| worked.identity() == identity)
}

/// Whether the forge's `dependency` records `blocker`. A blocker's stored
/// URL may take another route than the one the forge's listing builds, so
/// they compare by the items they name.
pub(in crate::progress) fn blocks(dependency: &Dependency, blocker: &ItemRef) -> bool {
    dependency.blocker.identity() == blocker.identity()
}

#[cfg(test)]
mod tests;
