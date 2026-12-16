use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::hub::{
    notices::{Fallback, Notice},
    routing::Told,
};
use shoal_store::Write;

use crate::daemon::config_state::ConfigState;

#[derive(Clone, Default)]
pub(crate) struct NoticeWriter(pub(crate) Option<Arc<ConfigState>>);

impl NoticeWriter {
    fn is_hub(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|config| config.current().machine.hub.enabled)
    }

    fn record(&self, tx: &Write<'_>, notice: Notice) -> Result<Option<Wake>> {
        shoal_hub::notices::record(tx, self.is_hub(), notice)
    }
}

impl shoal_spaces::daemon::NoticeRecords for NoticeWriter {
    fn record_notice(
        &self,
        tx: &Write<'_>,
        notice: Notice,
    ) -> Result<shoal_spaces::follow_ups::FollowUps> {
        Ok(self
            .record(tx, notice)?
            .map(shoal_spaces::follow_ups::FollowUps::wake)
            .unwrap_or_default())
    }

    fn notice_sequence(
        &self,
        state: &shoal_store::State,
        opener: &shoal_ids::space_ids::SpaceId,
    ) -> shoal_protocol::hub::notices::NoticeSequence {
        shoal_hub::notices::sequence(state, opener)
    }

    fn continue_notice_sequence(
        &self,
        tx: &Write<'_>,
        opener: &shoal_ids::space_ids::SpaceId,
        sequence: shoal_protocol::hub::notices::NoticeSequence,
    ) -> Result<()> {
        shoal_hub::notices::continue_sequence(tx, self.is_hub(), opener, sequence)
    }

    fn take_carried_completion(
        &self,
        tx: &shoal_store::Write<'_>,
        opener: &shoal_ids::space_ids::SpaceId,
    ) -> Option<shoal_protocol::hub::notices::ThreadChange> {
        shoal_hub::notices::take_carried_completion(tx, opener)
    }

    fn take_thread_change(
        &self,
        tx: &Write<'_>,
        opener: &shoal_ids::space_ids::SpaceId,
        number: u64,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> anyhow::Result<bool> {
        shoal_hub::notices::take_thread_change(tx, opener, number, change)
    }
}

impl shoal_coordination::daemon::NoticeRecords for NoticeWriter {
    fn record_event(
        &self,
        tx: &Write<'_>,
        told: Told,
        fallback: Fallback,
    ) -> Result<shoal_coordination::follow_ups::FollowUps> {
        Ok(self
            .record(tx, Notice::Event { told, fallback })?
            .map(shoal_coordination::follow_ups::FollowUps::wake)
            .unwrap_or_default())
    }
}
