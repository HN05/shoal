use shoal_ids::{bid_ids::BidId, member_ids::MemberId};
use shoal_protocol::hub::pool::{BidOutcome, PooledTask};
use shoal_schedule::placement::pool::{Bid, WINDOW};
use tokio::{sync::oneshot, time::Instant};

/// The bids for one task, and when the first came. A window its bids left
/// stays until it closes, so no later bid opens another before then.
pub(super) struct Window {
    pub(super) opened: Instant,
    kept: Vec<Kept>,
}

pub(crate) struct Joining {
    pub id: BidId,
    pub bid: Bid,
    /// The task's blocker revision the bid was made under.
    pub revision: u64,
    /// The link the bid came on, none for the hub's own.
    pub link: Option<u64>,
}

struct Kept {
    joined: Joining,
    answer: oneshot::Sender<BidOutcome>,
}

impl Window {
    pub(super) fn opened_now() -> Self {
        Self {
            opened: Instant::now(),
            kept: Vec::new(),
        }
    }

    /// Add `joining` in place of its machine's earlier bid, returning where
    /// its outcome comes.
    pub(super) fn join(&mut self, joining: Joining) -> oneshot::Receiver<BidOutcome> {
        let (answer, outcome) = oneshot::channel();
        (self.kept).retain(|kept| kept.joined.bid.machine != joining.bid.machine);
        self.kept.push(Kept {
            joined: joining,
            answer,
        });
        outcome
    }

    pub(super) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub(super) fn spent(&self) -> bool {
        self.is_empty() && self.opened.elapsed() >= WINDOW
    }

    pub(super) fn bids(&self) -> Vec<Bid> {
        (self.kept.iter())
            .map(|kept| kept.joined.bid.clone())
            .collect()
    }

    pub(super) fn id_of(&self, machine: &MemberId) -> Option<BidId> {
        let kept = (self.kept.iter()).find(|kept| &kept.joined.bid.machine == machine)?;
        Some(kept.joined.id.clone())
    }

    pub(super) fn withdraw(&mut self, id: &BidId) -> bool {
        let before = self.kept.len();
        self.lose_where(|joined| &joined.id == id);
        self.kept.len() < before
    }

    pub(super) fn withdraw_link(&mut self, machine: &MemberId, link: u64) {
        self.withdraw_where(|bid, came_on| &bid.machine == machine && came_on == Some(link));
    }

    pub(super) fn withdraw_older(&mut self, revision: u64) {
        self.lose_where(|joined| joined.revision != revision);
    }

    pub(super) fn withdraw_where(&mut self, leaves: impl Fn(&Bid, Option<u64>) -> bool) {
        self.lose_where(|joined| leaves(&joined.bid, joined.link));
    }

    fn lose_where(&mut self, leaves: impl Fn(&Joining) -> bool) {
        let (withdrawn, kept): (Vec<Kept>, Vec<Kept>) = (std::mem::take(&mut self.kept))
            .into_iter()
            .partition(|kept| leaves(&kept.joined));
        self.kept = kept;
        for kept in withdrawn {
            let _ = kept.answer.send(BidOutcome::Lost);
        }
    }

    /// Answer each bid: `winner` wins `task`, where the hub granted it one,
    /// and every other bid loses.
    pub(super) fn answer(self, winner: &BidId, task: Option<PooledTask>) {
        let mut task = task;
        for kept in self.kept {
            let outcome = match winner == &kept.joined.id {
                true => won_or_lost(task.take(), Some(kept.joined.id)),
                false => BidOutcome::Lost,
            };
            // A bidder that stopped waiting asks again, and its grant stands.
            let _ = kept.answer.send(outcome);
        }
    }
}

pub(super) fn won_or_lost(task: Option<PooledTask>, bid: Option<BidId>) -> BidOutcome {
    match task {
        Some(task) => BidOutcome::Won {
            task: Box::new(task),
            bid,
        },
        None => BidOutcome::Lost,
    }
}

#[cfg(test)]
mod tests;
