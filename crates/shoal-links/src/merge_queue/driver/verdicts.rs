//! What this machine's reviews say of the PRs queued in a repository, which
//! it announces so that every machine of its network gates them alike. Each
//! machine works its verdicts out whatever its own `[review]` settings say,
//! since the driver decides whether the gate applies.
use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge::items::{item::ItemRequests, list::ListRequests};
use shoal_forge_types::{
    ForgeRepo,
    items::{item::Current, link::ItemKind, list::Search},
};
use shoal_protocol::{
    hub::polls::{GateAnnouncement, GateSource, GateVerdict},
    model::Repository,
};

use super::queue_key;
use crate::{
    Links, daemon::Daemon, merge_queue::committed::fetched_settings, merge_review::pull_owner,
};

/// What this machine worked out of one repository's queued PRs.
pub(super) enum Worked {
    /// The repository's committed settings leave its queue off.
    Off,
    Verdicts(Vec<GateVerdict>),
    /// This machine could not read the PRs of the queue, which it names by
    /// forge host and path.
    Unread {
        queue: String,
        error: String,
    },
    /// This machine could not tell whether the repository's queue is on, or
    /// name the queue as the other machines do.
    Unknown {
        error: String,
    },
}

impl Worked {
    /// What the user should hear of the PRs held back while this machine
    /// cannot work out the verdicts of the repository called `name`: none
    /// where its settings require no merge review, since it then lets them
    /// in without verdicts.
    pub(super) fn held_back(&self, name: &str, review_required: bool) -> Option<String> {
        if !review_required {
            return None;
        }
        match self {
            Self::Off | Self::Verdicts(_) => None,
            Self::Unread { error, .. } => Some(format!(
                "the merge queue of {name} holds back the PRs that only a top-level \
                 reviewer cleared, since this machine cannot read its queued PRs: {error}"
            )),
            Self::Unknown { error } => Some(format!(
                "every merge queue, not only that of {name}, holds back the PRs that only \
                 a top-level reviewer cleared, since this machine cannot tell what that \
                 queue holds: {error}"
            )),
        }
    }
}

/// What this machine announces of every repository it worked out; not
/// worked out while it cannot tell which queues one of them holds.
pub(super) fn announcement(worked: Vec<Worked>) -> Option<GateAnnouncement> {
    let mut announcement = GateAnnouncement::default();
    for worked in worked {
        match worked {
            Worked::Off => {}
            Worked::Verdicts(verdicts) => announcement.verdicts.extend(verdicts),
            Worked::Unread { queue, .. } => announcement.unread.push(queue),
            Worked::Unknown { .. } => return None,
        }
    }
    Some(announcement)
}

impl Links {
    /// A repository whose PRs this machine cannot read announces its queue
    /// unread, so that no machine takes a missing owner's verdict for none.
    pub(super) async fn merge_gate_verdicts(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
    ) -> Worked {
        let queue = match fetched_settings(&repository.path).await {
            Ok(Some(queue)) => queue,
            Ok(None) => return Worked::Off,
            Err(error) => return unworked(repository, None, error),
        };
        let forge = match self.forges.checkout_forge(repository).await {
            Ok(forge) => forge,
            Err(error) => return unworked(repository, None, error),
        };
        match self
            .read_gate_verdicts(daemon, repository, &forge, &queue.label)
            .await
        {
            Ok(verdicts) => Worked::Verdicts(verdicts),
            Err(error) => unworked(repository, Some(&forge), error),
        }
    }

    async fn read_gate_verdicts(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        forge: &ForgeRepo,
        label: &str,
    ) -> Result<Vec<GateVerdict>> {
        let account = self.forges.agent_account();
        let search = Search::labelled(label);
        let labelled = forge.list(&account, ItemKind::Pr, &search).await?;
        let mut verdicts = Vec::new();
        for item in labelled {
            let pull = forge.read(&account, ItemKind::Pr, item.number).await?;
            verdicts.extend(gate_verdict(daemon, repository, forge, &pull).await);
        }
        Ok(verdicts)
    }
}

/// Logs why this machine could not work out the verdicts of `repository`.
fn unworked(repository: &Repository, forge: Option<&ForgeRepo>, error: anyhow::Error) -> Worked {
    log!("merge gates of {}: {error:#}", repository.display_name());
    let error = format!("{error:#}");
    match forge {
        Some(forge) => Worked::Unread {
            queue: queue_key(forge),
            error,
        },
        None => Worked::Unknown { error },
    }
}

/// The verdict of the reviews `shoal merge` would ask of `pull`, where
/// this machine holds them. An owner it cannot look up clears nothing,
/// so that a reviewer's verdict cannot stand in for it.
async fn gate_verdict(
    daemon: &dyn Daemon,
    repository: &Repository,
    forge: &ForgeRepo,
    pull: &Current,
) -> Option<GateVerdict> {
    let head = pull.head_sha.clone()?;
    let url = &pull.item.url;
    let branch = pull.local_head_branch(forge);
    let reviews = daemon.reviews();
    let (source, reviewed) =
        match pull_owner(daemon, Some(&repository.id), url, branch.as_ref()).await {
            Ok(Some(owner)) => (GateSource::Owner, Some(owner)),
            Ok(None) => match reviews.pull_reviewer(url).await {
                Ok(Some(reviewer)) => (GateSource::Reviewer, Some(reviewer)),
                Ok(None) => return None,
                Err(_) => (GateSource::Reviewer, None),
            },
            Err(_) => (GateSource::Owner, None),
        };
    let cleared = match reviewed {
        Some(workspace) => reviews
            .require_merge_review(&workspace, &head)
            .await
            .is_ok(),
        None => false,
    };
    Some(GateVerdict {
        pr: url.to_string(),
        head,
        source,
        cleared,
    })
}

#[cfg(test)]
mod tests;
