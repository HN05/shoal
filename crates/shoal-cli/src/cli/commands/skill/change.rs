//! `shoal skill add` and `rm`, which ask the daemon to change a skill
//! source, and answer what it asks first: which source to change, and
//! whether a diff may replace a skill.
use anyhow::{Result, ensure};
use shoal_protocol::skills::{
    Replacing, SkillChange, SkillChangeKind, SkillChangeOutcome, SkillChanged, SkillEdit,
};

use crate::cli::{
    args::integration::{SkillAddArgs, SkillRmArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
    ui,
};

impl LeafCommand for SkillAddArgs {
    const PATH: &'static [&'static str] = &["skill", "add"];
    const EFFECT: Effect = Effect::Action;
    type Output = SkillChanged;
}

impl LeafCommand for SkillRmArgs {
    const PATH: &'static [&'static str] = &["skill", "rm"];
    const EFFECT: Effect = Effect::Action;
    type Output = SkillChanged;
}

pub(in crate::cli::commands) async fn add(
    ctx: &CommandContext<SkillAddArgs>,
    args: SkillAddArgs,
) -> Result<i32> {
    // The path is the CLI's, relative to its own directory.
    let path = std::path::absolute(&args.path)?;
    let change = SkillChange {
        source: args.source,
        replace: if args.yes {
            Replacing::Any
        } else {
            Replacing::Ask
        },
        edit: SkillEdit::Add {
            path,
            name: args.name,
            description: args.description,
        },
    };
    send(ctx, change).await
}

pub(in crate::cli::commands) async fn remove(
    ctx: &CommandContext<SkillRmArgs>,
    args: SkillRmArgs,
) -> Result<i32> {
    let change = SkillChange {
        source: args.source,
        replace: Replacing::Ask,
        edit: SkillEdit::Remove { name: args.name },
    };
    send(ctx, change).await
}

/// Send `change`, answering each question the daemon asks, which it asks
/// once each: the source, then the replacement.
async fn send<C: LeafCommand + Prints<SkillChanged>>(
    ctx: &CommandContext<C>,
    mut change: SkillChange,
) -> Result<i32> {
    loop {
        match crate::client::skills::change(&ctx.paths, change.clone()).await? {
            SkillChangeOutcome::ChooseSource { sources } => {
                ensure!(
                    change.source.is_none(),
                    "the daemon asked for a source again"
                );
                change.source = Some(ui::pick_skill_source(ctx, &sources)?);
            }
            SkillChangeOutcome::ConfirmReplace {
                source,
                name,
                diff,
                accept,
            } => {
                let accepted = Replacing::Accepted { diff: accept };
                ensure!(
                    change.replace != accepted,
                    "the daemon asked to replace {name} again with the diff accepted"
                );
                // A diff asked again changed meanwhile, so it is shown anew.
                let question =
                    format!("{diff}\nReplace skill {name} in source {source} with this diff?");
                ensure!(
                    ui::confirm(ctx, &question, "--yes")?,
                    "{name} stays as source {source} has it"
                );
                change.replace = accepted;
            }
            SkillChangeOutcome::Changed(changed) => {
                ctx.emit(&message(&changed), changed)?;
                return Ok(0);
            }
        }
    }
}

fn message(changed: &SkillChanged) -> String {
    let SkillChanged { source, name, .. } = changed;
    let done = match changed.change {
        SkillChangeKind::Added => format!("Added skill {name} to source {source}"),
        SkillChangeKind::Updated => format!("Replaced skill {name} in source {source}"),
        SkillChangeKind::Removed => format!("Removed skill {name} from source {source}"),
        SkillChangeKind::Unchanged => {
            format!("Source {source} holds skill {name} as it is already")
        }
    };
    let pushed = (changed.commit.as_ref())
        .map(|commit| format!(" in commit {}", &commit[..commit.len().min(12)]))
        .unwrap_or_default();
    let adopted: Vec<String> = (changed.adopted.iter())
        .map(|directory| directory.display().to_string())
        .collect();
    let adopted = match adopted.as_slice() {
        [] => String::new(),
        directories => format!(
            "; Shoal now manages the local copy in {}",
            directories.join(", ")
        ),
    };
    format!("{done}{pushed}{adopted}")
}

#[cfg(test)]
mod tests;
