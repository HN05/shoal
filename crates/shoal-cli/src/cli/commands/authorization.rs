//! What this process's permissions let it take. The daemon decides each action
//! a permission key governs.
use anyhow::{Result, ensure};

use crate::{
    cli::{Command, context::Context},
    client::connection::Daemon as _,
    config::permissions::{Acting, PermissionKey},
};

/// Refuse a scoped process `command` where its space's permissions do not let
/// it take what it does, asking the daemon, which records the approval request
/// a permission asks for.
pub(super) async fn authorize(ctx: &Context, command: &Command) -> Result<()> {
    ensure!(
        !(command.rewrites_config() && ctx.inherits_scope()),
        "a scoped process changes Shoal's config only key by key, which it may check gives only the permissions it holds; ask the user to run this command"
    );
    // The daemon refuses a request with a scope token; ancestry also
    // catches a process that cleared its token.
    ensure!(
        !(command.belongs_to_user() && ctx.inherits_scope()),
        "only the user's own terminal, or a command it runs, such as over ssh, changes the network's machines or the shared config, or relays to the daemon"
    );
    if command.needs_scope_token() {
        scoped(ctx)?;
    }
    match command.permission() {
        Some(key) => authorize_in(ctx, key, command.repository()).await,
        None => Ok(()),
    }
}

/// Refuse a scoped process what the permission `key` governs, as
/// [`authorize`] refuses a command, once the command knows it takes it.
pub(in crate::cli::commands) async fn authorize_key(
    ctx: &Context,
    key: PermissionKey,
) -> Result<()> {
    authorize_in(ctx, key, None).await
}

/// Have the command's client carry the scope token an approval of what the
/// command does grants it, where the permission `key` holds it back.
async fn authorize_in(ctx: &Context, key: PermissionKey, repository: Option<&str>) -> Result<()> {
    if !scoped(ctx)? {
        return Ok(());
    }
    // The daemon decides the permission, so none can when no daemon of this
    // Shoal answers, as before a start or an install after an upgrade.
    if key == PermissionKey::Daemon {
        let answers = matches!(crate::cli::client::status(&ctx.paths).await, Ok(Some(_)));
        ensure!(
            answers,
            "no daemon of this Shoal answers to decide this process's daemon permission; ask the user to run this command"
        );
    }
    let repository = (repository.map(str::to_owned))
        .map(crate::cli::ui::repository_selector)
        .transpose()?;
    let action = command_line();
    let granted = crate::client::approvals::authorize(&ctx.paths, key, action, repository).await?;
    if let Some(token) = granted {
        ctx.paths.hold_grant(token);
    }
    Ok(())
}

/// Whether this process acts for a space, which its permissions bound: one
/// below a scoped process, refused when it cleared the scope token, without
/// which the daemon would take it for the user.
pub(in crate::cli::commands) fn scoped(ctx: &Context) -> Result<bool> {
    if !ctx.inherits_scope() {
        return Ok(false);
    }
    ensure!(
        ctx.paths.is_scoped(),
        "this process runs below a scoped one without its scope; run it where the agent runs"
    );
    Ok(true)
}

/// Whether this process may take what the permission `key` governs, at once
/// or after approval: always for the user.
pub(in crate::cli::commands) async fn permits(ctx: &Context, key: PermissionKey) -> Result<bool> {
    if !ctx.inherits_scope() {
        return Ok(true);
    }
    let held = crate::client::permissions::held_permissions(&ctx.paths, None).await?;
    Ok(held.acting(key) != Acting::Deny)
}

/// This process's command, as an approval request shows it.
pub(crate) fn command_line() -> String {
    let words: Vec<String> = std::iter::once("shoal".to_owned())
        .chain(std::env::args().skip(1))
        .collect();
    crate::shell::quote(&words)
}
