use anyhow::{Result, ensure};
use shoal_protocol::launches::{Launch, LaunchSource};

/// Refuses a source a client names itself, since only a machine vouches for
/// one.
pub fn start_source(launch: &Launch, from_elsewhere: bool) -> Result<LaunchSource> {
    let carried = launch.carried_source().cloned();
    ensure!(
        from_elsewhere || carried.is_none(),
        "only another joined machine names what made a start"
    );
    Ok(carried.unwrap_or(LaunchSource::Manual))
}

#[cfg(test)]
mod tests;
