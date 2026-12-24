use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::forge::items::link::LinkKind;
use shoal_protocol::launches::{LabelledMode, Launch};

use crate::scope::Caller;
use shoal_core::launches::{self, labels};

impl Spaces {
    pub async fn labelled_launch_mode(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<LabelledMode> {
        if !labels::names_item(launch)? {
            return Ok(LabelledMode::Unlabelled);
        }
        let modes = self.launch_modes(daemon, launch, caller).await?;
        let labelled = labels::labelled(launch, &modes)?;
        if labelled.is_empty() {
            return Ok(LabelledMode::Unlabelled);
        }
        let Some(repository) = self.checked_repository(daemon, launch, caller).await? else {
            return Ok(LabelledMode::Unlabelled);
        };
        Ok(
            match self
                .launch_item_labels(daemon, launch, &repository, caller)
                .await?
            {
                Some((item, carried)) => labels::labelled_mode(item, labelled, &carried),
                None => LabelledMode::Unlabelled,
            },
        )
    }

    pub(super) async fn launch_item_labels(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        repository: &RepositoryId,
        caller: &Caller,
    ) -> Result<Option<(String, Vec<String>)>> {
        if let Some(labels) = launch.item_labels.clone() {
            return Ok(named_item(launch)?.map(|item| (item, labels)));
        }
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(repository))
            .await?;
        let read = self.read_item_labels(daemon, launch, repository, caller);
        super::repository::unless_removed(&repo, read).await
    }

    async fn read_item_labels(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        repository: &RepositoryId,
        caller: &Caller,
    ) -> Result<Option<(String, Vec<String>)>> {
        let context = self.launch_read_context(repository, caller).await?;
        if let Some(pull) = launches::named_pull(launch) {
            let pull = (daemon.items().pull_request(&context, &pull, caller)).await?;
            return Ok(Some((pull.number.selector().to_string(), pull.labels)));
        }
        let Some(issue) = launches::named_issue(launch)? else {
            return Ok(None);
        };
        let read = daemon
            .items()
            .issue_details(&context, &issue, false, caller);
        let named = shoal_protocol::entities::item_text(LinkKind::Issue, &issue);
        Ok(Some((named, read.await?.labels)))
    }
}

fn named_item(launch: &Launch) -> Result<Option<String>> {
    if let Some(pull) = launches::named_pull(launch) {
        return Ok(Some(shoal_protocol::entities::item_text(
            LinkKind::Pr,
            &pull,
        )));
    }
    Ok((launches::named_issue(launch)?)
        .map(|issue| shoal_protocol::entities::item_text(LinkKind::Issue, &issue)))
}
