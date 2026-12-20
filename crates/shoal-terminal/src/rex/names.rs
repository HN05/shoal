//! The names of spaces and their sessions on Shoal's dedicated Rex server,
//! kept the same both ways. A label the user gives a session in Rex
//! renames its space, and a renamed space relabels its session. While no
//! follower watches the server, a session's label can change unseen, so a
//! new connection gives every session its space's name again.
use std::{collections::BTreeMap, path::Path, time::Duration};

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_rex::{
    SessionId,
    control::{
        ClientInfo, ClientKind, Control, Event, EventScope, SessionEvent, Subscription, Update,
        Updates,
    },
};
use tokio::time::timeout;

use super::groups::{associated, space_association};

const SOCKET: &str = "rex/control";
/// Only a hang guard: a wedged server would otherwise hold a rename's
/// answer, or the follower, forever.
const CALL_LIMIT: Duration = Duration::from_secs(30);

/// The spaces whose sessions the follower names, as the daemon knows them.
pub trait SpaceNames: Sync {
    /// The name of the space `id`, none once it is gone.
    fn name<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceName>>>;

    fn rename<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, Result<()>>;
}

/// What a session's label asks of Shoal, for the session of a space named
/// `name`.
#[derive(Debug, PartialEq, Eq)]
enum Change {
    Keep,
    Rename(SpaceName),
    /// The label is no space's name, such as an empty label, which Rex
    /// replaces with a name of its own, or one too wide.
    Relabel,
}

fn change(name: &SpaceName, label: &str) -> Change {
    if label == name.as_str() {
        return Change::Keep;
    }
    match SpaceName::parse(label) {
        Ok(renamed) if renamed == *name => Change::Relabel,
        Ok(renamed) => Change::Rename(renamed),
        Err(_) => Change::Relabel,
    }
}

/// Follow the dedicated server of `state`, keeping its spaces' session
/// labels and `spaces`' names the same, until the server holds no session.
/// The connection would otherwise keep the server from exiting to take a
/// staged update. Returns at once when no server listens.
pub async fn follow_session_names(state: &Path, spaces: &dyn SpaceNames) -> Result<()> {
    let socket = state.join(SOCKET);
    if !socket.exists() || associated(state)?.is_empty() {
        return Ok(());
    }
    let Ok((control, mut updates)) = connect(&socket).await else {
        return Ok(());
    };
    let mut labels = BTreeMap::new();
    while let Some(update) = updates.next().await {
        match update {
            Update::Snapshot(snapshot) => {
                labels = (snapshot.sessions.into_iter())
                    .map(|session| (session.id, session.label))
                    .collect();
                for (session, label) in &labels {
                    name_session(state, &control, spaces, session, label, false).await?;
                }
            }
            Update::Event { event, .. } => match event {
                Event::SessionCreated(session) => {
                    labels.insert(session.id, session.label);
                }
                Event::SessionDestroyed { session } => {
                    labels.remove(&session);
                }
                Event::Session {
                    session,
                    event: SessionEvent::LabelChanged { label },
                } => {
                    name_session(state, &control, spaces, &session, &label, true).await?;
                    labels.insert(session, label);
                }
                _ => {}
            },
            Update::Closed(_) => return Ok(()),
        }
        if labels.is_empty() {
            return Ok(());
        }
    }
    Ok(())
}

/// Bring `session`'s `label` and its space's name together: the space
/// takes a label the user `chose`, and the session otherwise takes the
/// space's name.
async fn name_session(
    state: &Path,
    control: &Control,
    spaces: &dyn SpaceNames,
    session: &SessionId,
    label: &str,
    chose: bool,
) -> Result<()> {
    let Some(space) = space_of(state, session)? else {
        return Ok(());
    };
    let Some(name) = spaces.name(&space).await? else {
        return Ok(());
    };
    match change(&name, label) {
        Change::Keep => Ok(()),
        Change::Rename(renamed) if chose => {
            spaces.rename(&space, &renamed).await?;
            if renamed.as_str() == label {
                return Ok(());
            }
            set_label(control, session, &renamed).await
        }
        Change::Rename(_) | Change::Relabel => set_label(control, session, &name).await,
    }
}

fn space_of(state: &Path, session: &SessionId) -> Result<Option<SpaceId>> {
    Ok((associated(state)?.into_iter())
        .find(|(_, associated)| associated == session.as_str())
        .map(|(space, _)| space))
}

async fn set_label(control: &Control, session: &SessionId, label: &SpaceName) -> Result<()> {
    let input = json!({"session_id": session, "label": label.as_str()});
    let call = control.call::<Value>("session.set_label", input);
    timeout(CALL_LIMIT, call)
        .await
        .context("Rex did not answer a session relabel in time")??;
    Ok(())
}

/// Give the session of the space `id` on the dedicated server of `state`
/// its new `name`, when the space has a session and the server runs.
pub async fn relabel_space_session(state: &Path, id: &SpaceId, name: &SpaceName) -> Result<()> {
    let socket = state.join(SOCKET);
    let Some(session) = space_association(state, id)? else {
        return Ok(());
    };
    if !socket.exists() {
        return Ok(());
    }
    let (control, _updates) = connect(&socket).await?;
    let session = SessionId::new(session);
    match set_label(&control, &session, name).await {
        Err(error) if missing_session(&error) => Ok(()),
        result => result,
    }
}

/// A control connection to the server at `socket` that follows its
/// sessions' events.
async fn connect(socket: &Path) -> Result<(Control, Updates)> {
    let client = ClientInfo {
        kind: ClientKind::Other,
        name: "shoal".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    let subscription = Subscription {
        scope: EventScope::Session,
        sessions: Vec::new(),
        terminal_tickets: false,
    };
    let connected = Control::connect(socket, client, subscription);
    let connected = timeout(CALL_LIMIT, connected).await;
    Ok(connected.context("Rex did not answer a control connection in time")??)
}

/// A session that ended since its association was read has no label to set.
fn missing_session(error: &anyhow::Error) -> bool {
    (error.downcast_ref::<shoal_rex::Error>()).is_some_and(shoal_rex::Error::is_missing_target)
}

#[cfg(test)]
mod tests;
