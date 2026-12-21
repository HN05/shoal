use anyhow::{Result, ensure};
use shoal_protocol::hub::{MachineSelector, SelectedMachine};

use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
    },
    client::{hub, output::Listing},
};

pub(super) async fn select(
    ctx: &Context,
    selector: Option<MachineSelector>,
) -> Result<Option<SelectedMachine>> {
    match selector {
        Some(selector) => Ok(Some(hub::select_machine(&ctx.paths, selector).await?)),
        None => Ok(None),
    }
}

/// Refuses an offline machine.
pub(super) async fn select_online(
    ctx: &Context,
    selector: Option<MachineSelector>,
) -> Result<Option<SelectedMachine>> {
    let machine = select(ctx, selector).await?;
    if let Some(machine) = &machine {
        ensure!(
            machine.online,
            "machine {} is offline. Try again when it connects",
            machine.name
        );
    }
    Ok(machine)
}

pub(super) async fn live(mut ctx: Context, selector: Option<MachineSelector>) -> Result<Context> {
    if let Some(machine) = select_online(&ctx, selector).await? {
        ctx.paths = ctx.paths.for_listing(machine);
    }
    Ok(ctx)
}

pub(super) fn heading(machine: Option<&SelectedMachine>) {
    if let Some(machine) = machine {
        let state = if machine.online {
            ""
        } else {
            " (offline, showing recorded alerts)"
        };
        outln!("Machine {}{state}", machine.name);
    }
}

impl<C> CommandContext<C> {
    pub(super) fn show_listing<T>(
        &self,
        machine: Option<&SelectedMachine>,
        value: T,
        render: impl FnOnce(&T),
    ) -> Result<()>
    where
        C: Prints<Listing<T>>,
    {
        if self.json {
            return self.emit("", Listing::new(machine, value));
        }
        heading(machine);
        render(&value);
        Ok(())
    }
}
