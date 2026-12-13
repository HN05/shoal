use super::read_process_stat;
use anyhow::{Context, Result};
use std::{error::Error, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::process) enum Field {
    State,
    Parent,
    Group,
    Terminal,
    ForegroundGroup,
    Flags,
    UserTime,
    SystemTime,
    ChildrenUserTime,
    ChildrenSystemTime,
    Start,
    Resident,
    EnvironmentEnd,
}

impl Field {
    /// Its position among the fields after the command name, which proc(5)
    /// numbers from 3.
    fn index(self) -> usize {
        match self {
            Self::State => 0,
            Self::Parent => 1,
            Self::Group => 2,
            Self::Terminal => 4,
            Self::ForegroundGroup => 5,
            Self::Flags => 6,
            Self::UserTime => 11,
            Self::SystemTime => 12,
            Self::ChildrenUserTime => 13,
            Self::ChildrenSystemTime => 14,
            Self::Start => 19,
            Self::Resident => 21,
            Self::EnvironmentEnd => 48,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Parent => "parent PID",
            Self::Group => "process group",
            Self::Terminal => "terminal",
            Self::ForegroundGroup => "foreground process group",
            Self::Flags => "flags",
            Self::UserTime => "user time",
            Self::SystemTime => "system time",
            Self::ChildrenUserTime => "waited-for children's user time",
            Self::ChildrenSystemTime => "waited-for children's system time",
            Self::Start => "start time",
            Self::Resident => "resident set size",
            Self::EnvironmentEnd => "environment end",
        }
    }
}

#[derive(Debug)]
pub(in crate::process) struct Stat {
    pid: u32,
    /// The fields after the parenthesized command name, which may hold any
    /// bytes, parentheses included.
    fields: String,
}

impl Stat {
    /// `None` once the process has exited or when `/proc` hides it.
    pub(in crate::process) fn read(pid: u32) -> Result<Option<Self>> {
        let record = read_process_stat(&format!("/proc/{pid}/stat"))?;
        Ok(record.map(|record| Self::parse(pid, &record)))
    }

    /// A record without a command name has no fields.
    pub(in crate::process) fn parse(pid: u32, record: &str) -> Self {
        let fields = record.rsplit_once(')').map_or("", |(_, fields)| fields);
        Self {
            pid,
            fields: fields.trim_ascii().to_owned(),
        }
    }

    /// The kernel separates the fields with one space each. A split on that
    /// character finds them through `memchr`, which unlike a scan for
    /// whitespace stays fast in a build without optimizations, where
    /// inventories read every process.
    pub(in crate::process) fn text(&self, field: Field) -> Result<&str> {
        (self.fields.split(' ').nth(field.index()))
            .filter(|text| !text.is_empty())
            .with_context(|| {
                format!(
                    "the stat record of process {} has no {}",
                    self.pid,
                    field.name()
                )
            })
    }

    pub(in crate::process) fn number<T>(&self, field: Field) -> Result<T>
    where
        T: FromStr,
        T::Err: Error + Send + Sync + 'static,
    {
        let text = match (field, self.text(field)?) {
            (Field::Group, "-1") => "0",
            (_, text) => text,
        };
        text.parse().with_context(|| {
            format!(
                "the stat record of process {} has an invalid {} {text:?}",
                self.pid,
                field.name()
            )
        })
    }

    /// Whether the process has exited, waiting to be reaped or being so.
    pub(in crate::process) fn exited(&self) -> Result<bool> {
        Ok(matches!(self.text(Field::State)?, "Z" | "X"))
    }
}

#[cfg(test)]
mod tests;
