//! A machine coming back after it handed its spaces over: it forgets the
//! hand-overs that ended.
use super::decide::Event;
use super::records::{self, HandingState};
use crate::{Hub, log};

impl Hub {
    /// Forget each hand-over of this machine that ended as it is back: the
    /// hub retires the spaces that went once it names them, and a later
    /// hand-over tries those that stayed or that a restart cut off. A
    /// release the hub never confirmed waits for its answer.
    pub(super) async fn forget_handed_over(&self) {
        let unconfirmed = |state| state != HandingState::Unconfirmed;
        let forgot =
            (self.store).write(move |tx| records::change_each(tx, unconfirmed, Event::Back));
        if let Err(error) = forgot.await {
            log!("hub: could not forget the hand-overs that ended: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
