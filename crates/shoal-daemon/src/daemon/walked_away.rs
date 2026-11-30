//! Read whether the user walked away from this machine, while the
//! `keep_awake` in effect admits nothing new then or walking away puts it at
//! risk, as `docs/design/hub.md` describes.
use shoal_daemon_base::slow_record;
use std::{sync::Arc, time::Duration};

use shoal_power::presence::{Platform, away, connect};

use super::{Manager, log};

/// How often the platform is read while the user's absence counts.
const INTERVAL: Duration = Duration::from_secs(5);

pub(super) async fn run(manager: Arc<Manager>) {
    if let Some(platform) = connect().await {
        follow(&manager, platform).await;
    }
}

/// Tell the hub at each reading whether the user is away, while that puts
/// the machine at risk, and the agents while `keep_awake` acts on it; each
/// hears that they are there otherwise.
async fn follow(manager: &Manager, mut platform: impl Platform) {
    let mut failure = None;
    loop {
        let read = async {
            let acts = manager.agents.keep_awake().stops_when_away();
            let risks = manager.hub.reads_walking_away();
            let away = (acts || risks) && walked_away(&mut platform, &mut failure).await;
            manager.hub.walked_away(risks && away);
            manager.agents.user_away(manager, acts && away).await;
        };
        slow_record::pass("walked away", read).await;
        tokio::time::sleep(INTERVAL).await;
    }
}

/// Whether the user walked away as `platform` reads it, as though they
/// are there when it cannot read it, logging a `failure` once until it
/// changes or a reading succeeds.
async fn walked_away(platform: &mut impl Platform, failure: &mut Option<String>) -> bool {
    match away(platform).await {
        Ok(away) => {
            *failure = None;
            away
        }
        Err(error) => {
            let error = format!("{error:#}");
            if failure.as_ref() != Some(&error) {
                log!("walked away: unreadable, so the user counts as present: {error}");
                *failure = Some(error);
            }
            false
        }
    }
}
