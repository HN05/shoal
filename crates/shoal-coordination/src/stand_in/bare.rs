use shoal_daemon_base::Absent;

use super::outbox::Outbox;
use crate::daemon::{
    AlertRecords, NoticeRecords, Records, ReviewRecords, SpaceRecords, TurnRecords,
};

/// The records of a test that writes its own store: alerts queue for any
/// space it holds, and events for other machines wait in `outbox`.
#[derive(Default)]
pub(crate) struct Bare {
    pub(crate) outbox: Outbox,
}

impl Records for Bare {
    fn notices(&self) -> &dyn NoticeRecords {
        &self.outbox
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        &Absent
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        &Absent
    }

    fn turns(&self) -> &dyn TurnRecords {
        &Absent
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &super::alert_records::Queuing
    }
}
