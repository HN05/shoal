//! A command handler's context, which prints only what its command declares.
use std::{marker::PhantomData, ops::Deref};

use anyhow::Result;

use super::Context;
use crate::{
    cli::{
        leaf::{LeafCommand, Printed, Prints},
        output::{Palette, Style},
    },
    client::output::{self, Output},
};

/// The context of the leaf command `C`. Its printing accepts only what
/// converts into `C`'s output, so printing another type fails to compile.
pub(in crate::cli) struct CommandContext<C> {
    context: Context,
    command: PhantomData<fn() -> C>,
}

impl Context {
    /// This context, typed by the leaf command whose arguments are `_args`.
    pub(in crate::cli) fn typed<C: LeafCommand>(mut self, _args: &C) -> CommandContext<C> {
        self.command = C::PATH.iter().map(ToString::to_string).collect();
        CommandContext {
            context: self,
            command: PhantomData,
        }
    }
}

impl<C> Deref for CommandContext<C> {
    type Target = Context;

    fn deref(&self) -> &Context {
        &self.context
    }
}

impl<C: LeafCommand> CommandContext<C> {
    pub fn emit<T: Output>(&self, message: &str, value: T) -> Result<()>
    where
        C: Prints<T::Owned>,
    {
        match self.json {
            true => outln!("{}", output::json_read_as::<Printed<C>>(&value)?),
            false => outln!("{message}"),
        }
        Ok(())
    }

    /// Style a human-facing outcome without changing its machine-readable
    /// value. It shadows [`Context::emit_styled`], as `emit` and `show` shadow
    /// theirs, so no untyped printing is reachable by method call.
    #[expect(dead_code, reason = "no command moved so far prints a styled outcome")]
    pub fn emit_styled<T: Output>(&self, style: Style, message: &str, value: T) -> Result<()>
    where
        C: Prints<T::Owned>,
    {
        self.emit(&Palette::stdout(self.json).paint(style, message), value)
    }

    pub fn show<T: Output>(&self, value: &T, text: impl FnOnce(&T)) -> Result<()>
    where
        C: Prints<T::Owned>,
    {
        match self.json {
            true => outln!("{}", output::json_read_as::<Printed<C>>(value)?),
            false => text(value),
        }
        Ok(())
    }
}
