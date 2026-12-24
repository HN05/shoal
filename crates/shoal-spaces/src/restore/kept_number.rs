use crate::{daemon::Daemon, model::RestoredSpace};

/// The space is back either way, so a number that cannot be confirmed only
/// warns.
pub(super) async fn answer_kept_number(daemon: &dyn Daemon, restored: &mut RestoredSpace) {
    let space = &mut restored.space;
    match daemon.hub().reopened_number(&space.id, space.number).await {
        Ok(number) => space.number = number,
        Err(error) => restored
            .warnings
            .push(format!("cannot confirm the space number: {error:#}")),
    }
}
