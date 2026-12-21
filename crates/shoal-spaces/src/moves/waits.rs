use shoal_ids::space_ids::SpaceId;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceWait {
    pub waiting: Option<SpaceId>,
    pub on: WaitedFor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitedFor {
    Space(SpaceId),
    QueuedAgent(Option<SpaceId>),
}

/// A moved launch's own wait goes with it, kept failed for `shoal resume`, so
/// the move parts none of those.
pub fn parted(moved: &HashSet<SpaceId>, waits: Vec<SpaceWait>) -> Vec<SpaceWait> {
    let moves = |space: Option<&SpaceId>| space.is_some_and(|space| moved.contains(space));
    (waits.into_iter())
        .filter(|wait| {
            let on = match &wait.on {
                WaitedFor::Space(space) => Some(space),
                WaitedFor::QueuedAgent(space) => space.as_ref(),
            };
            !moves(wait.waiting.as_ref()) && moves(on)
        })
        .collect()
}

pub fn ensure_none_parted(
    parted: &[SpaceWait],
    name: impl Fn(&SpaceId) -> String,
) -> anyhow::Result<()> {
    if parted.is_empty() {
        return Ok(());
    }
    let queued = "an agent queued to open a new space";
    let lines: Vec<String> = (parted.iter())
        .map(|wait| {
            let queued_in = |space: Option<&SpaceId>| match space {
                Some(space) => format!("the agent queued in {}", name(space)),
                None => queued.to_owned(),
            };
            let waiting = queued_in(wait.waiting.as_ref());
            let on = match &wait.on {
                WaitedFor::Space(space) => name(space),
                WaitedFor::QueuedAgent(space) => queued_in(space.as_ref()),
            };
            format!("{waiting} waits for {on}")
        })
        .collect();
    anyhow::bail!(
        "a queued agent here waits for a space the move takes, which this machine's queue would then count as removed:\n  {}\nmove the spaces once these agents have started, or cancel their launches with shoal queue cancel",
        lines.join("\n  ")
    )
}

#[cfg(test)]
mod tests;
