use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_protocol::{
    config::check::{ConfigCheck, ConfigFiles, FileCheck, Outcome},
    reach::Question,
};

use crate::{
    cli::{
        args::service::ConfigCheckArgs,
        context::{CommandContext, Context},
        output::{Palette, Style},
        ui,
    },
    protocol::ConfigTarget,
};

/// Check the global files, the Lua files Shoal's Rex server loads and the
/// repository files of `file`'s place, of `repository`, or else of the
/// current space, and exit 1 on an error.
pub(in crate::cli::commands) async fn check(
    ctx: &CommandContext<ConfigCheckArgs>,
    file: Option<PathBuf>,
    repository: Option<String>,
) -> Result<i32> {
    let files = match (file, repository) {
        (Some(file), _) => crate::config::check::files_at(&ctx.paths, &absolute(&file)?)?,
        (None, Some(repository)) => {
            let target = ConfigTarget::Repository(ui::named_repository(ctx, repository).await?);
            crate::client::config::files(&ctx.paths, target).await?
        }
        (None, None) => current_files(ctx).await?,
    };
    let mut check = crate::config::check::check(&ctx.paths, &files);
    check.files.extend(rex_checks(ctx).await?);
    let valid = check.is_valid();
    let palette = Palette::stdout(ctx.json);
    ctx.show(check, |check| out!("{}", render(check, palette)))?;
    Ok(if valid { 0 } else { 1 })
}

/// The Lua files Shoal's Rex server loads, checked by the Rex release
/// Shoal installed. Without one, a check of an existing file would need a
/// download, so it is skipped with a warning.
async fn rex_checks(ctx: &Context) -> Result<Vec<FileCheck>> {
    let layers = crate::config::check::rex_layers(&ctx.paths, &ctx.env);
    if !layers.iter().any(|layer| layer.path.is_file()) {
        return Ok(Vec::new());
    }
    let checks = shoal_terminal::managed_rex::check_layers(&ctx.paths.state, &layers).await?;
    Ok(checks.unwrap_or_else(|| {
        eprintln!(
            "warning: Shoal has installed no Rex release, so no Rex config is checked; \
             a start in Shoal's Rex server installs one"
        );
        Vec::new()
    }))
}

fn absolute(file: &Path) -> Result<PathBuf> {
    Ok(std::env::current_dir()?.join(file))
}

/// The repository files of the space the process acts in, or of the
/// registered checkout of its directory. The global files need no daemon,
/// so they are checked alone while none runs.
async fn current_files(ctx: &Context) -> Result<ConfigFiles> {
    let located = async {
        let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
        match super::current_target(ctx, &spaces.into_workspaces()).await? {
            Some(target) => crate::client::config::files(&ctx.paths, target).await,
            None => Ok(ConfigFiles::default()),
        }
    };
    match located.await {
        Err(error) if crate::client::connection::is_unreachable(&error) => {
            eprintln!(
                "warning: the daemon is not running, so no repository's config is checked; \
                 name a file to check one"
            );
            Ok(ConfigFiles::default())
        }
        located => located,
    }
}

fn render(check: &ConfigCheck, palette: Palette) -> String {
    let files = check.files.iter().map(|file| file_lines(file, palette));
    let combined = (check.combined.as_ref()).map(|outcome| {
        let subject = "the repository config over the global config";
        outcome_lines(outcome, subject, palette)
    });
    files.chain(combined).collect()
}

fn file_lines(file: &FileCheck, palette: Palette) -> String {
    let subject = format!("{}: {}", file.layer, file.path.display());
    outcome_lines(&file.outcome, &subject, palette)
}

fn outcome_lines(outcome: &Outcome, subject: &str, palette: Palette) -> String {
    match outcome {
        Outcome::Valid => format!("{} {subject}\n", palette.paint(Style::Success, "valid")),
        Outcome::Invalid { error } => {
            let lines: String = error.lines().map(|line| format!("    {line}\n")).collect();
            format!(
                "{} {subject}\n{lines}",
                palette.paint(Style::Error, "invalid")
            )
        }
        Outcome::Unchecked => format!(
            "{} {subject} {}\n",
            palette.paint(Style::Muted, "unchecked"),
            palette.paint(Style::Muted, "(it combines with an invalid file)")
        ),
    }
}

#[cfg(test)]
mod tests;
