//! The step each pooled start this machine holds or claimed is in, which it
//! records before the step's effect, so a crash or a lost answer resumes
//! the step rather than losing or doubling the start.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

/// Where this machine's part in a pooled start stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// It asks the hub for its claim of the start, or runs the start it
    /// claimed, which records the space here.
    Claiming,
    /// It recorded the space of the start it claimed.
    Claimed,
    /// It removes what it made of the start and records it waiting again.
    Returning,
    /// It removed its waiting record, as another machine claimed the start.
    Retired,
}

impl Step {
    fn as_str(self) -> &'static str {
        match self {
            Self::Claiming => "claiming",
            Self::Claimed => "claimed",
            Self::Returning => "returning",
            Self::Retired => "retired",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "claiming" => Self::Claiming,
            "claimed" => Self::Claimed,
            "returning" => Self::Returning,
            "retired" => Self::Retired,
            other => bail!("unknown pool step {other:?}"),
        })
    }
}

/// Record that the start of `space` is at `step` here.
pub(super) fn set(tx: &Write<'_>, space: &SpaceId, step: Step) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool_steps(space_id, step) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET step=excluded.step",
        params![space, step.as_str()],
    )?;
    Ok(())
}

/// Forget the step of the start of `space` here.
pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM hub_pool_steps WHERE space_id=?1", [space])?;
    Ok(())
}

/// The step of the start of `space` here, if any.
pub(super) fn of(db: &Connection, space: &SpaceId) -> Result<Option<Step>> {
    let text: Option<String> = db
        .query_row(
            "SELECT step FROM hub_pool_steps WHERE space_id=?1",
            [space],
            |row| row.get(0),
        )
        .optional()?;
    text.as_deref().map(Step::parse).transpose()
}

/// Every start this machine records a step of.
pub(super) fn all(db: &Connection) -> Result<Vec<(SpaceId, Step)>> {
    let mut statement = db.prepare("SELECT space_id, step FROM hub_pool_steps")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let mut steps = Vec::new();
    for row in rows {
        let (space, text) = row?;
        steps.push((space, Step::parse(&text)?));
    }
    Ok(steps)
}

#[cfg(test)]
mod tests;
