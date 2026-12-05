//! What made a start on the machine that runs it: the source the joined
//! machine that sent the start there vouches for, else `manual`. See
//! `docs/design/hub.md#what-a-launch-carries`.
use anyhow::{Result, ensure};
use shoal_protocol::launches::{Launch, LaunchSource};

/// What made `launch`, which `from_elsewhere` says another joined machine
/// forwarded here: the source that machine carried with it, else a start
/// its client made. Refuses a source a client names itself, since only a
/// machine vouches for one.
pub fn start_source(launch: &Launch, from_elsewhere: bool) -> Result<LaunchSource> {
    let carried = (launch.forwarded.as_ref()).and_then(|carried| carried.source.clone());
    ensure!(
        from_elsewhere || carried.is_none(),
        "only another joined machine names what made a start"
    );
    Ok(carried.unwrap_or(LaunchSource::Manual))
}

#[cfg(test)]
mod tests;
