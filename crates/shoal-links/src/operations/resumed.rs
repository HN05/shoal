//! What the caller of an operation hears once a restarted daemon, whose
//! worker no caller follows, ended it.
use shoal_daemon_base::alerts::About;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;

use crate::daemon::Daemon;

/// Tell the agent of the space `scope`, which asked for the operation, or
/// else its coordinator or the user.
pub(crate) async fn tell_caller(
    daemon: &dyn Daemon,
    scope: &SpaceId,
    kind: AlertKind,
    message: String,
) {
    if *scope != SpaceId::root()
        && daemon
            .alerts()
            .tell_space(scope, kind, message.clone())
            .await
    {
        return;
    }
    let about = About {
        id: (*scope != SpaceId::root()).then(|| scope.clone()),
        ..About::default()
    };
    daemon.alerts().notify_about(about, kind, message).await;
}
