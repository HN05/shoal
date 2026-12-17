use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_forge::ci::checks::{CheckRequests, failed_log_summary, validate_check_name};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    ci::checks::CheckLog,
    items::{
        link::{ItemKind, LinkKind, Selection},
        reference::ItemRef,
    },
    updates::Update,
};
use shoal_protocol::{
    protocol::{MAX_FRAME, RepoTarget},
    space_names::SpaceSelector,
};

use crate::{
    Links,
    daemon::Daemon,
    place::{Access, Place},
    space::LinkSpace,
    target::NOTHING_LINKED,
};

impl Links {
    pub async fn summarize_failed_checks(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        updates: &mut [Update],
    ) {
        let Ok(space) = self.link_space(daemon, space).await else {
            return;
        };
        let target = RepoTarget::from(space.item_context());
        for index in 0..updates.len() {
            let update = &updates[index];
            let Some(check) = &update.check else { continue };
            let Ok(pull) = ItemRef::parse_kind(LinkKind::Pr, &update.url) else {
                continue;
            };
            if !check.result.failed()
                || !self
                    .forges
                    .item_forge(&pull)
                    .await
                    .is_ok_and(|forge| forge.supports(Capability::ReadJobLogs))
            {
                continue;
            }
            let selection = Selection {
                kind: Some(LinkKind::Pr),
                input: Some(pull.into()),
            };
            let log =
                (self.check_log(daemon, &target, &selection, &check.name, Caller::root())).await;
            let Some(summary) = failed_log_summary(log) else {
                continue;
            };
            let message = format!(
                "{}{summary}; read the log with shoal view {} --check '{}'",
                update.message,
                update.url,
                check.name.replace('\'', "'\\''")
            );
            let previous = std::mem::replace(&mut updates[index].message, message);
            if serde_json::to_vec(updates).map_or(true, |bytes| bytes.len() >= MAX_FRAME - 1024) {
                updates[index].message = previous;
            }
        }
    }

    pub async fn check_log(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        selection: &Selection,
        name: &str,
        caller: &Caller,
    ) -> Result<CheckLog> {
        validate_check_name(name)?;
        let target = (self.selection_target(daemon, target, selection, true, caller)).await?;
        let account = match target.own {
            true => self.forges.agent_account(),
            false => self.elsewhere_account(Access::Read, caller),
        };
        let space = target.own_place().and_then(Place::space);
        let forge = target.forge()?;
        let pull = self.check_log_pr(space, forge, selection).await?;
        forge.failed_check_log(&account, &pull, name).await
    }

    async fn check_log_pr(
        &self,
        space: Option<&LinkSpace>,
        forge: &ForgeRepo,
        selection: &Selection,
    ) -> Result<ItemRef> {
        if !matches!(selection.kind, None | Some(LinkKind::Pr)) {
            bail!(ONE_PR);
        }
        let Some(space) = space else {
            let input = (selection.input.as_ref()).context(NOTHING_LINKED)?;
            return ItemRef::in_repository(forge, LinkKind::Pr, input);
        };
        let selection = Selection {
            kind: Some(LinkKind::Pr),
            input: selection.input.clone(),
        };
        let prs = self
            .selection_items(space, &selection, |state, id, _| {
                crate::linked::assigned_items(state, id, Some(ItemKind::Pr))
            })
            .await?;
        match prs.as_slice() {
            [pull] if pull.kind() == LinkKind::Pr => Ok(pull.clone()),
            _ => bail!(ONE_PR),
        }
    }
}

const ONE_PR: &str = "select one PR to read a check log; use shoal view pr<number> --check <name>";

#[cfg(test)]
mod tests;
