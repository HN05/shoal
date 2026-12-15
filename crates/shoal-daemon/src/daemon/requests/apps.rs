//! The daemon's answers to [`AppMethod`] requests, and who may send them.
use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::Result;
use shoal_apps::{Holder, Watched, Writing};
use shoal_protocol::{
    apps::store::EntryPiece, scope_tokens::ScopeToken, space_names::SpaceSelector,
};

use super::super::{
    Manager,
    answer::Answer,
    apps::{Keeper, Socket},
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{AppMethod, Body, ConfigTarget};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: AppMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    let device = caller.device.as_ref().map(|device| &device.id);
    let keeper = match method.kept_in() {
        Some(kept) => keeper(manager, Holder::of(kept, device)).await?,
        None => Keeper::Here(Holder::Own),
    };
    if let Keeper::Hub { device } = &keeper
        && relayed_to_hub(&method)
    {
        let (manager, scope, device) = (manager.clone(), scope.cloned(), device.clone());
        return Ok(Answer::connection(move |stream, id, startup| async move {
            let operation = holds_operation(&method).then_some(startup);
            let held = operation.is_some();
            manager
                .relay_from_hub(stream, (id, scope), (method, device), held)
                .await
        }));
    }
    let holder = match &keeper {
        Keeper::Here(holder) => holder.clone(),
        Keeper::Hub { .. } => Holder::Shared,
    };
    Ok(Answer::Body(match method {
        AppMethod::ReadAppConfig { app, target } => {
            Body::AppConfig(manager.apps.app_config(&**manager, &app, target).await?)
        }
        AppMethod::ReadAppEntry { app, key, .. } => {
            let stored = manager.apps.read_entry(holder, app, key).await?;
            Body::AppEntryPieces(stored.map(EntryPiece::split).unwrap_or_default())
        }
        AppMethod::ListAppEntries { app, prefix, .. } => {
            let listed = manager.apps.list_entries(holder, app, prefix);
            return Ok(Answer::pages(listed.await, Body::AppEntries));
        }
        AppMethod::DeleteAppEntry {
            app, key, replaces, ..
        } => {
            manager
                .apps
                .delete_entry(holder, app, key, replaces)
                .await?;
            Body::Ok
        }
        AppMethod::WriteAppEntry {
            app, write, size, ..
        } => {
            let manager = manager.clone();
            let writing = Writing { app, write, size };
            let scope = scope.cloned();
            return Ok(Answer::connection(
                move |stream, id, operation| async move {
                    // Held until the entry is written and answered.
                    let _operation = operation;
                    manager
                        .answer_write(stream, id, keeper, writing, scope)
                        .await
                },
            ));
        }
        AppMethod::WatchAppEntries { app, prefix, .. } => {
            let manager = manager.clone();
            let scope = scope.cloned();
            let watched = Watched {
                holder,
                app,
                prefix,
            };
            return Ok(Answer::connection(move |stream, id, startup| async move {
                // Each write takes an operation of its own.
                drop(startup);
                let mut socket = Socket::new(manager.clone(), stream, id, scope);
                manager.apps.watch_entries(watched, &mut socket).await
            }));
        }
    }))
}

/// Whether this daemon relays `method` to the hub that keeps its entries
/// whole: a write's bytes pass through this daemon, which sends them on.
fn relayed_to_hub(method: &AppMethod) -> bool {
    match method {
        AppMethod::ReadAppConfig { .. }
        | AppMethod::ReadAppEntry { .. }
        | AppMethod::ListAppEntries { .. }
        | AppMethod::DeleteAppEntry { .. }
        | AppMethod::WatchAppEntries { .. } => true,
        AppMethod::WriteAppEntry { .. } => false,
    }
}

/// Whether `method`, relayed to the hub, holds its operation until
/// answered: a watch goes on, and each of its writes takes an operation of
/// its own.
fn holds_operation(method: &AppMethod) -> bool {
    match method {
        AppMethod::ReadAppConfig { .. }
        | AppMethod::ReadAppEntry { .. }
        | AppMethod::ListAppEntries { .. }
        | AppMethod::WriteAppEntry { .. }
        | AppMethod::DeleteAppEntry { .. } => true,
        AppMethod::WatchAppEntries { .. } => false,
    }
}

/// Who keeps `holder`'s entries: once this machine joined a hub, the hub
/// the shared ones and devices', and else this daemon.
async fn keeper(manager: &Manager, holder: Holder) -> Result<Keeper> {
    let at_hub = match holder {
        Holder::Own => false,
        Holder::Shared | Holder::Device(_) => manager.shares_through_hub().await?,
    };
    Ok(match (holder, at_hub) {
        (Holder::Shared, true) => Keeper::Hub { device: None },
        (Holder::Device(device), true) => Keeper::Hub {
            device: Some(device),
        },
        (holder, _) => Keeper::Here(holder),
    })
}

impl Checked for AppMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ReadAppConfig { .. }
            | Self::ReadAppEntry { .. }
            | Self::ListAppEntries { .. }
            | Self::WriteAppEntry { .. }
            | Self::DeleteAppEntry { .. }
            | Self::WatchAppEntries { .. } => None,
        }
    }
}

impl Scoped for AppMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            AppMethod::ReadAppConfig { target, .. } => match target {
                ConfigTarget::Space(space) => Some(space),
                ConfigTarget::Repository(repository) => {
                    *repository = manager
                        .coordination
                        .own_repository(
                            manager,
                            caller,
                            repository,
                            "scoped processes read only their own repository's config",
                        )
                        .await?;
                    None
                }
                ConfigTarget::Global => None,
            },
            AppMethod::ReadAppEntry { .. }
            | AppMethod::ListAppEntries { .. }
            | AppMethod::WriteAppEntry { .. }
            | AppMethod::DeleteAppEntry { .. }
            | AppMethod::WatchAppEntries { .. } => None,
        })
    }

    fn need(&self) -> Need {
        match self {
            AppMethod::ReadAppConfig { .. }
            | AppMethod::ReadAppEntry { .. }
            | AppMethod::ListAppEntries { .. }
            | AppMethod::WatchAppEntries { .. } => Need::ReadControlled(Reading::Only),
            AppMethod::WriteAppEntry { .. } | AppMethod::DeleteAppEntry { .. } => Need::Control,
        }
    }
}
