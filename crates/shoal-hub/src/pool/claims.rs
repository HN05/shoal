//! The pooled starts and CI jobs this machine claims, from a start's bid
//! or a job's claim until the hub settles its grant: a start's claim holds
//! its slot while the machine bids and prepares it, and a crash that cuts
//! the recording off records the task again. A job's claim stays while the
//! job waits here, which the machine may give back.
use std::collections::HashSet;

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::Write;

/// Where this machine's claim of a pooled start or CI job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Its admission picked the start and it bids for it, holding a slot
    /// for it meanwhile.
    Bidding,
    /// It won the start and records its space.
    Claimed,
    /// It recorded the space and queued its launch, which stays this
    /// machine's own: a cancel of it here stands.
    Recorded,
    /// It queued the CI job in its space, which waits here until admission
    /// starts it or this machine gives it back to the pool.
    Queued,
}

impl Step {
    fn as_str(self) -> &'static str {
        match self {
            Self::Bidding => "bidding",
            Self::Claimed => "claimed",
            Self::Recorded => "recorded",
            Self::Queued => "queued",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "bidding" => Self::Bidding,
            "claimed" => Self::Claimed,
            "recorded" => Self::Recorded,
            "queued" => Self::Queued,
            other => bail!("unknown pool claim step {other:?}"),
        })
    }
}

/// A pooled start or CI job this machine claimed.
#[derive(Debug, Clone)]
pub struct Claimed {
    pub space: SpaceId,
    pub step: Step,
    /// The repository whose limit the slot it holds counts toward.
    pub repository: Option<RepositoryId>,
}

/// Record that this machine's admission picked the start of `space` in
/// `repository`, which it bids for, holding a slot for it meanwhile. A
/// claim already recorded stays as it is.
pub(super) fn bid(
    tx: &Write<'_>,
    space: &SpaceId,
    repository: Option<&RepositoryId>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool_claims(space_id, step, repository_id) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO NOTHING",
        params![space, Step::Bidding.as_str(), repository],
    )?;
    Ok(())
}

/// Record that this machine claimed the start of `space`, as the hub
/// granted it.
pub(super) fn claim(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool_claims(space_id, step) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET step=excluded.step",
        params![space, Step::Claimed.as_str()],
    )?;
    Ok(())
}

/// Record that this machine claims the CI job it queued itself in `space`,
/// which the pool granted it, unless it records a claim of `space` already.
pub(super) fn keep_queued(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool_claims(space_id, step) VALUES (?1,?2)
         ON CONFLICT(space_id) DO NOTHING",
        params![space, Step::Queued.as_str()],
    )?;
    Ok(())
}

/// Record that the claim of `space` is at `step`.
pub(super) fn set(tx: &Write<'_>, space: &SpaceId, step: Step) -> Result<()> {
    tx.execute(
        "UPDATE hub_pool_claims SET step=?2 WHERE space_id=?1",
        params![space, step.as_str()],
    )?;
    Ok(())
}

/// The step of this machine's claim of `space`, if it records one.
pub(super) fn step_of(db: &Connection, space: &SpaceId) -> Result<Option<Step>> {
    let step: Option<String> = db
        .query_row(
            "SELECT step FROM hub_pool_claims WHERE space_id=?1",
            [space],
            |row| row.get(0),
        )
        .optional()?;
    step.as_deref().map(Step::parse).transpose()
}

/// Forget the claim of `space`: its grant settled, or the start it was cut
/// off from runs again from the hub's grant.
pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM hub_pool_claims WHERE space_id=?1", [space])?;
    Ok(())
}

/// Forget every claim at its bid, whether any was, as a machine in no hub
/// does: no hub grants them.
pub(super) fn forget_bidding(tx: &Write<'_>) -> Result<bool> {
    let forgotten = tx.execute(
        "DELETE FROM hub_pool_claims WHERE step=?1",
        [Step::Bidding.as_str()],
    )?;
    Ok(forgotten > 0)
}

/// The spaces of the claims at their first step, which a crash may have cut
/// off before their launch was queued.
pub(super) fn recording(db: &Connection) -> Result<HashSet<SpaceId>> {
    Ok((all(db)?.into_iter())
        .filter(|claimed| claimed.step == Step::Claimed)
        .map(|claimed| claimed.space)
        .collect())
}

/// The spaces of the claims whose bids have yet to settle.
pub(super) fn bidding(db: &Connection) -> Result<Vec<SpaceId>> {
    Ok((all(db)?.into_iter())
        .filter(|claimed| claimed.step == Step::Bidding)
        .map(|claimed| claimed.space)
        .collect())
}

/// Every claim this machine records.
pub(crate) fn all(db: &Connection) -> Result<Vec<Claimed>> {
    let mut statement = db.prepare("SELECT space_id, step, repository_id FROM hub_pool_claims")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, SpaceId>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<RepositoryId>>(2)?,
        ))
    })?;
    let mut claims = Vec::new();
    for row in rows {
        let (space, step, repository) = row?;
        claims.push(Claimed {
            space,
            step: Step::parse(&step)?,
            repository,
        });
    }
    Ok(claims)
}

#[cfg(test)]
mod tests;
