//! A command handler's context, which prints only what its command declares.
use std::{marker::PhantomData, ops::Deref};

use anyhow::Result;

use super::Context;
use crate::{
    cli::{
        leaf::{LeafCommand, Printed, Prints},
        output::{Palette, Style},
    },
    client::output,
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

#[cfg(test)]
impl Context {
    /// This context, typed by the leaf command `C`, for a test that has no
    /// arguments to parse.
    pub(in crate::cli) fn typed_as<C: LeafCommand>(self) -> CommandContext<C> {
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
    pub fn emit<T>(&self, message: &str, value: T) -> Result<()>
    where
        C: Prints<T>,
    {
        match self.json {
            true => outln!("{}", json_line::<C, T>(value)?),
            false => outln!("{message}"),
        }
        Ok(())
    }

    /// Style a human-facing outcome without changing its machine-readable
    /// value. It shadows [`Context::emit_styled`], as `emit` and `show` shadow
    /// theirs, so no untyped printing is reachable by method call.
    pub fn emit_styled<T>(&self, style: Style, message: &str, value: T) -> Result<()>
    where
        C: Prints<T>,
    {
        self.emit(&Palette::stdout(self.json).paint(style, message), value)
    }

    pub fn show<T>(&self, value: T, text: impl FnOnce(&T)) -> Result<()>
    where
        C: Prints<T>,
    {
        match self.json {
            true => outln!("{}", json_line::<C, T>(value)?),
            false => text(&value),
        }
        Ok(())
    }
}

/// A worker reports through the context of the command that runs it, so it
/// prints only what that command declares.
impl<C: Prints<T>, T> shoal_workers::report::Report<T> for CommandContext<C> {
    fn report(&self, text: &str, value: T) -> Result<()> {
        self.emit(text, value)
    }

    fn report_json(&self, value: T) -> Result<()> {
        match self.json {
            true => self.emit("", value),
            false => Ok(()),
        }
    }
}

/// `value` as the JSON line `C` prints for it, for a command that prints
/// before it has a context.
pub(in crate::cli) fn json_line<C: Prints<T>, T>(value: T) -> Result<String> {
    Ok(output::json_read_as::<Printed<C>>(&C::printed(value))?)
}
