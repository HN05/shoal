//! What a read changes of a watch.
use std::time::Duration;

use anyhow::Result;
use shoal_protocol::time::UnixTime;
use shoal_protocol::watches::WatchedChange;

use crate::daemon::Place;
use crate::identity::Identity;
use crate::observe::{Follows, Reading, observe};
use crate::records::{Heard, Member, StoredWatch, What};

/// A space that is done for no longer misses no more than one that reads
/// at its usual pace.
const BRIEF: Duration = Duration::from_secs(30);

/// A read of a watch.
pub(crate) enum Read {
    Read(Result<Reading>),
    /// The entity its path starts from is gone.
    Gone(Identity),
}

pub(crate) enum Followed {
    Goes {
        watch: Box<StoredWatch>,
        /// None where nothing could be read.
        members: Option<Vec<Member>>,
        changes: Vec<Heard>,
    },
    Ends {
        changes: Vec<Heard>,
    },
}

impl Followed {
    /// Whether the watch has yet to be read since its suspension.
    pub(crate) fn suspended(&self) -> bool {
        match self {
            Self::Goes { watch, .. } => watch.suspended.is_some(),
            Self::Ends { .. } => false,
        }
    }
}

/// What `read`, made at `at`, changes of `watch`, which last saw `held`.
pub(crate) fn follow(watch: &StoredWatch, held: Vec<Member>, read: Read, at: UnixTime) -> Followed {
    let mut watch = watch.clone();
    let reading = match read {
        Read::Gone(root) => {
            return Followed::Ends {
                changes: ended(&watch, &held, root, at),
            };
        }
        Read::Read(Err(error)) => {
            watch.unread = vec![format!("{error:#}")];
            return Followed::Goes {
                watch: Box::new(watch),
                members: None,
                changes: Vec::new(),
            };
        }
        Read::Read(Ok(reading)) => reading,
    };
    let follows = match watch.suspended.take() {
        Some(suspension) if at.duration_since(suspension.since) > BRIEF => Follows::Suspension,
        _ => Follows::Closely,
    };
    watch.unread = reading.partial.clone();
    let held = watch.begun.then_some(held);
    watch.begun = true;
    let observed = observe(&watch.on, held, reading, follows, at);
    Followed::Goes {
        watch: Box::new(watch),
        members: Some(observed.members),
        changes: observed.changes,
    }
}

/// One change stands for all of its members, which went with `root`.
pub(crate) fn ended(
    watch: &StoredWatch,
    held: &[Member],
    root: Identity,
    at: UnixTime,
) -> Vec<Heard> {
    let selector = watch.path.root().map(shoal_selectors::Selector::from);
    match (watch.on.tells(WatchedChange::Removed), selector) {
        (true, Some(selector)) => vec![Heard {
            name: (held.iter())
                .find(|member| member.identity == root)
                .and_then(|member| member.name.clone()),
            identity: root,
            selector,
            what: What::Removed,
            at,
        }],
        _ => Vec::new(),
    }
}

/// `watch` with its path at the number its root has now.
pub(crate) fn placed(mut watch: StoredWatch, place: Option<Place>) -> StoredWatch {
    if let Some(Place::At(root)) = place
        && let Some(path) = watch.path.rooted(root)
    {
        watch.path = path;
    }
    watch
}

#[cfg(test)]
mod tests;
