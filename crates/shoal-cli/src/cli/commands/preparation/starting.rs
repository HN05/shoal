use anyhow::Result;
use shoal_workers::{hosting::Caller, starts::Starting};

use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
        output::{Palette, Style},
        shell,
    },
    client::output::starts::Started,
    model::Workspace,
};

impl<C: Prints<Started>> Starting for CommandContext<C> {
    fn caller(&self) -> Caller<'_> {
        Context::caller(self)
    }

    fn prepared(&self, workspace: &Workspace, reused: bool) -> Result<()> {
        let text = format!(
            "{} {} {}",
            if reused { "Opened" } else { "Created" },
            Palette::stdout(self.json).paint(Style::Heading, &workspace.name),
            super::reports::location_phrase(workspace),
        );
        self.emit(&text, Started::Workspace(workspace.clone()))
    }

    fn not_integrated(&self) {
        shell::not_integrated(self.json);
    }
}
