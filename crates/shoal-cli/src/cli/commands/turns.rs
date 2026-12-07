//! `shoal stop --interrupt`: the daemon of the machine each space runs on
//! types its agents' own interrupt keys into their places. Every space is
//! checked before any is interrupted, and one Shoal then fails to interrupt
//! does not keep it from the others.
use crate::cli::ui::Acting;
use anyhow::{Result, anyhow, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Located;

use crate::client::output::agents::{Agent, Interrupted};
use crate::{
    cli::{
        args::{SpaceTargets, lifecycle::StopArgs},
        commands::space_selection::{self, on_machine},
        context::{CommandContext, Context},
        ui,
    },
    model::{InterruptedTurns, TurnInterruption},
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

pub(super) async fn interrupt(
    ctx: &CommandContext<StopArgs>,
    targets: SpaceTargets,
) -> Result<i32> {
    let located = space_selection::located(ctx, targets, false, &interrupting()).await?;
    if ctx.inherits_scope() {
        super::stop::ensure_below(ctx, &super::stop::here(&located))?;
    }
    let spaces: Vec<_> = located.iter().map(TargetSpace::of).collect();
    check_each(ctx, &spaces).await?;
    let mut report = ui::Report::new("interrupt");
    let mut any = false;
    for space in &spaces {
        let turns = match space.interrupt(ctx).await {
            Ok(interrupted) => interrupted.turns,
            Err(error) => {
                any = true;
                report.failed(ctx, &space.name, &error);
                continue;
            }
        };
        for turn in turns {
            any = true;
            space.report(ctx, &mut report, turn);
        }
    }
    let summary = if any { "" } else { "No running agent turns" };
    report.finish(ctx, summary, |interrupted, failed| Interrupted {
        interrupted,
        failed,
    })
}

/// Refuse all before any is interrupted when the daemon of a space's machine
/// cannot interrupt every running turn there.
async fn check_each(ctx: &Context, spaces: &[TargetSpace]) -> Result<()> {
    let mut refusals = Vec::new();
    for space in spaces {
        let checked = crate::client::agents::check_interrupt(SpaceSelector::id(&space.id));
        if let Err(error) = checked.send(&ctx.paths).await {
            refusals.push(format!("{}: {error:#}", space.described()));
        }
    }
    ensure!(
        refusals.is_empty(),
        "cannot interrupt these spaces, so none was interrupted:\n  {}",
        refusals.join("\n  ")
    );
    Ok(())
}

/// A selected space, with the other joined machine it runs on.
struct TargetSpace {
    id: SpaceId,
    name: SpaceName,
    machine: Option<String>,
}

impl TargetSpace {
    fn of(located: &Located) -> Self {
        match located {
            Located::Here(space) => Self {
                id: space.id.clone(),
                name: space.name.clone(),
                machine: None,
            },
            Located::Elsewhere { space, machine } => Self {
                id: space.space.id.clone(),
                name: space.space.name.clone(),
                machine: Some(machine.name.clone()),
            },
        }
    }

    async fn interrupt(&self, ctx: &Context) -> Result<InterruptedTurns> {
        crate::client::agents::interrupt_turns(SpaceSelector::id(&self.id))
            .send(&ctx.paths)
            .await
    }

    /// Report the interrupt of `turn`, done or failed.
    fn report(&self, ctx: &Context, report: &mut ui::Report<Agent>, turn: TurnInterruption) {
        let described = format!("{} in {}", turn.agent, self.described());
        match turn.error {
            None => report.done(
                ctx,
                &format!("Interrupted the turn of {described}"),
                self.agent(turn.agent),
            ),
            Some(error) => report.failed(ctx, &self.name, &anyhow!("{described}: {error}")),
        }
    }

    fn agent(&self, agent: crate::agent::Agent) -> Agent {
        Agent {
            space: self.name.clone(),
            agent: Some(agent),
            machine: self.machine.clone(),
        }
    }

    fn described(&self) -> String {
        on_machine(&self.name, self.machine.as_deref())
    }
}

/// The daemon of the space's machine interrupts its agents' turns.
pub(super) fn interrupting() -> Acting {
    Acting::request(crate::client::agents::interrupt_turns)
}

#[cfg(test)]
mod tests;
