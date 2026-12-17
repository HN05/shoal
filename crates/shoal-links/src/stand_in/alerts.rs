//! The alerts the test's requests sent.
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::About;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;

use super::StandIn;
use crate::daemon::Alerts;

/// An alert the stand-in took. `agent` names the space whose agent heard
/// it; without one, the user or a coordinator heard it about `about`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub agent: Option<SpaceId>,
    pub about: Option<SpaceId>,
    pub kind: AlertKind,
    pub message: String,
}

impl Alerts for StandIn {
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool> {
        let runs = self.agents.lock().unwrap().contains(id);
        if runs {
            self.told.lock().unwrap().push(Told {
                agent: Some(id.clone()),
                about: None,
                kind,
                message,
            });
        }
        Box::pin(async move { runs })
    }

    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        self.told.lock().unwrap().push(Told {
            agent: None,
            about: about.id,
            kind,
            message,
        });
        Box::pin(async {})
    }
}
