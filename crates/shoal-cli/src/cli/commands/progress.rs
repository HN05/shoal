use crate::cli::args::coordination::ProgressArgs;
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use std::io::Read;

use anyhow::{Context as _, Result, bail, ensure};

use crate::{
    cli::{
        context::Context,
        output::{Palette, Style},
        text::Text,
        ui::{self, Acting, Fallback},
    },
    client::progress,
};
use shoal_protocol::{
    progress::{
        Blocker, NamedBlocker, PlanStep, Progress, ProgressChange, RecordedBlocker, StepNumber,
        StepState,
    },
    space_names::SpaceSelector,
};

pub(super) struct BlockerFlags {
    pub add: Option<String>,
    pub reason: Option<String>,
    pub remove: Option<String>,
    /// The step it blocks; the space without one.
    pub step: Option<StepNumber>,
}

impl LeafCommand for ProgressArgs {
    const PATH: &'static [&'static str] = &["progress"];
    const EFFECT: Effect = Effect::Action;
    type Output = Option<Progress>;
}

pub(super) async fn run(
    ctx: &CommandContext<ProgressArgs>,
    space: Option<SpaceArg>,
    status: Option<String>,
    steps: bool,
    blocker: BlockerFlags,
) -> Result<i32> {
    let changes_own = status.is_some() || steps || blocker.add.is_some();
    let acting = reporting(changes_own, blocker.remove.is_some());
    let mut changes = changes(status, steps)?;
    let blocker = blocker_change(ctx, blocker).await?;
    let space = ui::maybe_space_of(ctx, space).await?;
    let space = ui::select_space(ctx, space, Fallback::Picker(&acting)).await?;
    if let Some(blocker) = blocker {
        changes.push(blocker.resolve(ctx, &space).await?);
    }
    let progress = match changes.is_empty() {
        true => progress::get(space).send(&ctx.paths).await?,
        false => apply(ctx, space, changes).await?,
    };
    ctx.show(progress, |progress| {
        render(progress.as_ref(), Palette::stdout(ctx.json))
    })?;
    Ok(0)
}

/// An invalid status line is refused before anything is read, picked or
/// changed.
fn changes(status: Option<String>, steps: bool) -> Result<Vec<ProgressChange>> {
    if let Some(status) = status.as_deref().filter(|status| !status.is_empty()) {
        shoal_protocol::progress::validate_line("status lines", status)?;
    }
    let mut changes = Vec::new();
    if steps {
        changes.push(ProgressChange::Steps(read_steps()?));
    }
    if let Some(status) = status {
        changes.push(ProgressChange::Status(
            Some(status).filter(|status| !status.is_empty()),
        ));
    }
    Ok(changes)
}

enum BlockerChange {
    Add {
        blocker: NamedBlocker,
        step: Option<StepNumber>,
        reason: String,
    },
    Remove {
        blocker: NamedBlocker,
        step: Option<StepNumber>,
    },
}

/// An invalid blocker or reason is refused before anything is picked or
/// changed.
async fn blocker_change(ctx: &Context, flags: BlockerFlags) -> Result<Option<BlockerChange>> {
    let BlockerFlags {
        add,
        reason,
        remove,
        step,
    } = flags;
    Ok(match (add, remove) {
        (Some(add), _) => {
            let reason = reason.context("--add-blocker needs --reason")?;
            shoal_protocol::progress::validate_line("blocker reasons", &reason)?;
            Some(BlockerChange::Add {
                blocker: super::blockers::named(ctx, add).await?,
                step,
                reason,
            })
        }
        (None, Some(remove)) => Some(BlockerChange::Remove {
            blocker: super::blockers::named(ctx, remove).await?,
            step,
        }),
        (None, None) => {
            ensure!(
                step.is_none(),
                "--step goes with --add-blocker or --remove-blocker"
            );
            None
        }
    })
}

impl BlockerChange {
    async fn resolve(self, ctx: &Context, space: &SpaceSelector) -> Result<ProgressChange> {
        Ok(match self {
            Self::Add {
                blocker,
                step,
                reason,
            } => ProgressChange::AddBlocker {
                blocker: super::blockers::resolved(ctx, blocker, Some(space)).await?,
                step,
                reason,
            },
            Self::Remove { blocker, step } => ProgressChange::RemoveBlocker {
                blocker: super::blockers::resolved(ctx, blocker, Some(space)).await?,
                step,
            },
        })
    }
}

async fn apply(
    ctx: &Context,
    space: SpaceSelector,
    changes: Vec<ProgressChange>,
) -> Result<Option<Progress>> {
    let mut progress = None;
    for change in changes {
        progress = (progress::set(space.clone(), change))
            .send(&ctx.paths)
            .await?;
    }
    Ok(progress)
}

fn read_steps() -> Result<Vec<PlanStep>> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .context("read the task list from stdin")?;
    task_list(&text)
}

/// One `- [ ] name` or `- [x] name` per line; blank lines are skipped and any
/// other line is refused.
pub(in crate::cli) fn task_list(text: &str) -> Result<Vec<PlanStep>> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| task(line).with_context(|| format!("line {}", at + 1)))
        .collect()
}

fn task(line: &str) -> Result<PlanStep> {
    let item = line.trim_start();
    let item = (item.strip_prefix("- ").or_else(|| item.strip_prefix("* ")))
        .context("expected a task such as `- [ ] name` or `- [x] name`")?;
    let (state, name) = match item.get(..3) {
        Some("[ ]") => (StepState::Pending, &item[3..]),
        Some("[x]" | "[X]") => (StepState::Done, &item[3..]),
        _ => bail!("expected `[ ]` or `[x]` after the list marker"),
    };
    let name = name.trim();
    shoal_protocol::progress::validate_line("step names", name)?;
    Ok(PlanStep {
        name: name.to_owned(),
        state,
        key: None,
    })
}

fn render(progress: Option<&Progress>, palette: Palette) {
    let Some(progress) = progress else {
        outln!("No progress reported.");
        return;
    };
    for line in lines(progress, palette) {
        outln!("{line}");
    }
}

/// The status line, the space's blockers, then each numbered step with its
/// blockers, the current one marked.
pub(in crate::cli::commands) fn lines(progress: &Progress, palette: Palette) -> Vec<String> {
    let mut lines: Vec<String> = progress.status.iter().cloned().collect();
    lines.extend(blocker_lines(&progress.blockers));
    lines.extend(step_lines(progress, palette));
    lines
}

pub(in crate::cli) fn render_section(
    out: &mut Text,
    progress: Option<&Progress>,
    palette: Palette,
) {
    let Some(progress) = progress else {
        writeln!(out, "Progress:      none");
        return;
    };
    writeln!(out, "Progress:      {}", summary(progress));
    if let Some(status) = &progress.status {
        writeln!(out, "  {status}");
    }
    for line in blocker_lines(&progress.blockers) {
        writeln!(out, "  {line}");
    }
    for line in step_lines(progress, palette) {
        writeln!(out, "  {line}");
    }
}

fn summary(progress: &Progress) -> String {
    let steps = match progress.steps.len() {
        0 => "no steps".to_owned(),
        total => format!("{}/{total} steps", progress.done()),
    };
    match progress.blocked() {
        true => format!("{steps}, blocked"),
        false => steps,
    }
}

fn blocker_lines(blockers: &[RecordedBlocker]) -> Vec<String> {
    (blockers.iter())
        .map(|blocker| {
            let mut cause = blocker.cause();
            if !blocker.name.contains(&blocker.target) {
                cause.push_str(&format!(" ({})", blocker.target));
            }
            let mut line = format!("Blocked by {cause}: {}", blocker.reason);
            if let Some(error) = &blocker.lookup_failed {
                line += &format!(" (lookup failed: {error})");
            }
            line
        })
        .collect()
}

fn step_lines(progress: &Progress, palette: Palette) -> Vec<String> {
    let width = progress.steps.len().to_string().len();
    let mut lines = Vec::new();
    for (number, step) in progress.numbered_steps() {
        let check = if step.done { "[x]" } else { "[ ]" };
        let line = format!("{number:>width$}. {check} {}", step.name);
        lines.push(match progress.current == Some(number) {
            true => format!("{}  {}", palette.paint(Style::Heading, &line), "(current)"),
            false => line,
        });
        let indent = " ".repeat(width + 2);
        lines.extend(
            (blocker_lines(&step.blockers).into_iter()).map(|line| format!("{indent}{line}")),
        );
    }
    lines
}

/// The request a progress command's picker offers spaces for: one that
/// changes its space's own progress, one that removes a blocker of a space
/// below too, or one that reads.
pub(super) fn reporting(changes_own: bool, removes_blocker: bool) -> Acting {
    match (changes_own, removes_blocker) {
        (true, _) => Acting::request(|space| progress::set(space, ProgressChange::Status(None))),
        (false, true) => Acting::request(|space| {
            let blocker = Blocker::Space(String::new());
            progress::set(
                space,
                ProgressChange::RemoveBlocker {
                    blocker,
                    step: None,
                },
            )
        }),
        (false, false) => Acting::request(progress::get),
    }
}

#[cfg(test)]
mod tests;
