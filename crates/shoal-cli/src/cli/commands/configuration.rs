use crate::cli::ui::Acting;
use anyhow::{Context as _, Result, ensure};
use shoal_protocol::reach::Question;
use std::path::PathBuf;

use crate::client::output::{
    config::{ConfigEdit, Edited, Reference},
    daemon::Reloaded,
};
use crate::{
    cli::{
        args::service::{
            ConfigCheckArgs, ConfigReferenceArgs, ConfigReloadArgs, ConfigSetArgs, ConfigShowArgs,
            ConfigUnsetArgs,
        },
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand, Prints},
        output::{Palette, Style},
        ui,
    },
    config::options::Entry,
    config_file::edits::Change,
    protocol::ConfigTarget,
};
use shoal_protocol::config::check::ConfigCheck;
use shoal_protocol::model::{LocalConfigEdit, Workspace};
use shoal_protocol::space_names::SpaceSelector;

const REFERENCE: &str = include_str!("configuration/reference.md");

mod check;
pub(super) use check::check;

impl LeafCommand for ConfigSetArgs {
    const PATH: &'static [&'static str] = &["config", "set"];
    const EFFECT: Effect = Effect::Action;
    type Output = ConfigEdit;
}

impl LeafCommand for ConfigUnsetArgs {
    const PATH: &'static [&'static str] = &["config", "unset"];
    const EFFECT: Effect = Effect::Action;
    type Output = ConfigEdit;
}

impl LeafCommand for ConfigShowArgs {
    const PATH: &'static [&'static str] = &["config", "show"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Entry>;
}

impl LeafCommand for ConfigReferenceArgs {
    const PATH: &'static [&'static str] = &["config", "reference"];
    const EFFECT: Effect = Effect::Read;
    type Output = Reference;
}

impl LeafCommand for ConfigCheckArgs {
    const PATH: &'static [&'static str] = &["config", "check"];
    const EFFECT: Effect = Effect::Read;
    type Output = ConfigCheck;
}

impl LeafCommand for ConfigReloadArgs {
    const PATH: &'static [&'static str] = &["config", "reload"];
    const EFFECT: Effect = Effect::Action;
    type Output = Reloaded;
}

pub(super) fn sets(assignments: Vec<String>) -> Result<Vec<Change>> {
    ensure!(
        assignments.len().is_multiple_of(2),
        "expected KEY VALUE pairs; {} has no value",
        assignments.last().expect("clap requires assignments")
    );
    let mut assignments = assignments.into_iter();
    Ok(std::iter::from_fn(|| {
        Some(Change {
            key: assignments.next()?,
            value: assignments.next(),
        })
    })
    .collect())
}

pub(super) fn unsets(keys: Vec<String>) -> Vec<Change> {
    keys.into_iter()
        .map(|key| Change { key, value: None })
        .collect()
}

pub(super) enum EditedFile {
    Global,
    Shared,
    Local(String),
}

impl EditedFile {
    pub(super) fn new(repository: Option<String>, shared: bool) -> Self {
        match (repository, shared) {
            (Some(repository), _) => Self::Local(repository),
            (None, true) => Self::Shared,
            (None, false) => Self::Global,
        }
    }
}

pub(super) async fn edit<C: Prints<Edited> + Prints<LocalConfigEdit>>(
    ctx: &CommandContext<C>,
    changes: Vec<Change>,
    file: EditedFile,
) -> Result<i32> {
    let (path, backup) = match file {
        EditedFile::Local(repository) => return edit_local(ctx, changes, repository).await,
        EditedFile::Global => edit_global(ctx, &changes).await?,
        // Only the user's own terminal gets here: see `belongs_to_user`.
        EditedFile::Shared => crate::config::Config::edit_shared(&ctx.paths, &changes)?,
    };
    let reloaded = reload_daemon(ctx).await;
    ctx.emit(
        &reload_message(format!("Updated {}", path.display()), reloaded),
        Edited {
            config: path,
            backup,
            daemon_reloaded: reloaded,
        },
    )?;
    Ok(0)
}

async fn edit_global(ctx: &Context, changes: &[Change]) -> Result<(PathBuf, Option<PathBuf>)> {
    ensure_edits_held(ctx, changes).await?;
    let admin = crate::config::permissions::PermissionKey::Admin;
    crate::cli::commands::authorization::authorize_key(ctx, admin).await?;
    crate::config::Config::edit(&ctx.paths, changes)
}

/// The daemon holds off moves and removal while it edits. It reads the file on
/// each request, so nothing reloads.
async fn edit_local<C: Prints<LocalConfigEdit>>(
    ctx: &CommandContext<C>,
    changes: Vec<Change>,
    repository: String,
) -> Result<i32> {
    let repository = crate::cli::ui::named_repository(ctx, repository).await?;
    let edit =
        crate::client::repositories::edit_local_config(&ctx.paths, repository, changes).await?;
    ctx.emit(&format!("Updated {}", edit.config.display()), edit)?;
    Ok(0)
}

/// Refuse a scoped process `changes` to the global config that would give
/// its space a permission it does not hold, before it asks for the `admin`
/// permission to make them; the daemon checks a repository's.
async fn ensure_edits_held(ctx: &Context, changes: &[Change]) -> Result<()> {
    if !crate::cli::commands::authorization::scoped(ctx)? {
        return Ok(());
    }
    let held = crate::client::permissions::held_permissions(&ctx.paths, None).await?;
    crate::config_file::edits::ensure_permissions_held(changes, &held)
}

pub(super) async fn reload(ctx: &CommandContext<ConfigReloadArgs>) -> Result<i32> {
    let report = crate::client::config::reload(&ctx.paths)
        .await?
        .context("the daemon will read the new settings when it starts")?;
    print_diagnostics(&report.diagnostics);
    ctx.emit_styled(
        Style::Success,
        "Daemon reloaded the global and shared config",
        Reloaded { reloaded: true },
    )?;
    Ok(0)
}

/// Apply a saved global file to a running daemon. The file is already saved,
/// so a daemon that cannot reload it is a warning rather than a failure.
pub(super) async fn reload_daemon(ctx: &Context) -> bool {
    match crate::client::config::reload(&ctx.paths).await {
        Ok(Some(report)) => {
            print_diagnostics(&report.diagnostics);
            true
        }
        Ok(None) => false,
        Err(error) => {
            eprintln!(
                "warning: the daemon could not apply the new settings ({error:#}). Retry with shoal config reload"
            );
            false
        }
    }
}

fn print_diagnostics(diagnostics: &[String]) {
    for diagnostic in diagnostics {
        eprintln!("{diagnostic}\n");
    }
    if !diagnostics.is_empty() {
        eprintln!(
            "Shoal applied valid settings and used lower layers or defaults for the ignored settings."
        );
        eprintln!("Fix the files, then run shoal config check and shoal config reload.");
    }
}

pub(super) fn reload_message(message: String, reloaded: bool) -> String {
    if reloaded {
        format!("{message}. The daemon reloaded the configuration")
    } else {
        message
    }
}

pub(super) async fn show(
    ctx: &CommandContext<ConfigShowArgs>,
    workspace: Option<SpaceSelector>,
    repository: Option<String>,
) -> Result<i32> {
    let target = match repository {
        Some(repository) => ConfigTarget::Repository(ui::named_repository(ctx, repository).await?),
        None => target(ctx, workspace).await?,
    };
    let report = crate::client::config::report(&ctx.paths, target).await?;
    let (entries, warnings) = (report.entries, report.warnings);
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
    ctx.show(entries, |entries| {
        let palette = Palette::stdout(ctx.json);
        for entry in entries {
            let value = serde_json::to_string(&entry.value).expect("serialize config value");
            let source = match &entry.file {
                Some(file) => format!("({}, {})", entry.layer, file.display()),
                None => format!("({})", entry.layer),
            };
            outln!(
                "{} = {} {}",
                entry.key,
                value,
                palette.paint(Style::Muted, source)
            );
        }
    })?;
    Ok(0)
}

pub(super) fn reference(ctx: &CommandContext<ConfigReferenceArgs>) -> Result<i32> {
    let reference = Reference {
        reference: REFERENCE.to_owned(),
    };
    ctx.show(reference, |_| out!("{REFERENCE}"))?;
    Ok(0)
}

async fn target(ctx: &Context, explicit: Option<SpaceSelector>) -> Result<ConfigTarget> {
    if let Some(workspace) = explicit {
        return Ok(ConfigTarget::Space(workspace));
    }
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces();
    if let Some(target) = current_target(ctx, &workspaces).await? {
        return Ok(target);
    }
    let picked = ui::pick_workspace(ctx, workspaces, "workspace", &reading()).await?;
    Ok(ConfigTarget::Space(SpaceSelector::id(&picked)))
}

/// The workspace a scoped process acts for, among `workspaces`, else the
/// repository it acts in: a chat's, or that of the checkout or worktree the
/// user's terminal runs in, which names no workspace.
async fn current_target(ctx: &Context, workspaces: &[Workspace]) -> Result<Option<ConfigTarget>> {
    if let Some(own) = crate::workspace_context::own(workspaces, ctx.workspace_scoping()) {
        return Ok(Some(ConfigTarget::Space(SpaceSelector::id(&own.id))));
    }
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    let repository = super::issues::current_repository_id(ctx, &repositories).await?;
    Ok(repository.map(|id| ConfigTarget::Repository(id.into())))
}

pub(super) fn reading() -> Acting {
    Acting::request(|space| crate::client::config::layered_config(ConfigTarget::Space(space)))
}
