use std::{sync::Arc, time::Duration};

use shoal_power::presence::{Platform, away, connect};

use super::{Manager, log};

const READ_INTERVAL: Duration = Duration::from_secs(5);

pub(super) async fn run(manager: Arc<Manager>) {
    if let Some(platform) = connect(&manager.host).await {
        follow(&manager, platform).await;
    }
}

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
        manager.slow_record.pass("walked away", read).await;
        tokio::time::sleep(READ_INTERVAL).await;
    }
}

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
