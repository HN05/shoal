//! Reading what a demo shows where it runs.
use anyhow::{Context as _, Result};
use shoal_protocol::demos::Launch;

use super::named;

/// What the demo `launch` describes shows, read where it runs: its place,
/// or the session nested there, whether or not the place still shows it.
pub async fn demo_screen(launch: &Launch) -> Result<String> {
    let place = launch.origin.clone().into_typed();
    named(place.host)
        .demos()
        .with_context(|| format!("{} cannot read demos", place.host))?
        .demo_screen(&place)
        .await
}
