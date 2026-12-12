use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::pool::{BidOutcome, PooledTask};
use shoal_schedule::placement::pool::Bid;
use tokio::{sync::oneshot, time::Instant};

/// The bids for one task, and when the window opened.
pub(super) struct Window {
    pub(super) opened: Instant,
    kept: Vec<Kept>,
}

/// One machine's bid in a window.
struct Kept {
    bid: Bid,
    /// The task's blocker revision the bid was made under.
    revision: u64,
    /// The link the bid came on, none for the hub's own.
    link: Option<u64>,
    /// Where its answer goes while its call waits.
    answer: Option<oneshot::Sender<BidOutcome>>,
}

impl Window {
    pub(super) fn opened_now() -> Self {
        Self {
            opened: Instant::now(),
            kept: Vec::new(),
        }
    }

    /// Add `bid`, made under the blocker `revision`, which came on `link`,
    /// in place of its machine's earlier bid, returning where its outcome
    /// comes.
    pub(super) fn join(
        &mut self,
        bid: Bid,
        revision: u64,
        link: Option<u64>,
    ) -> oneshot::Receiver<BidOutcome> {
        let (answer, outcome) = oneshot::channel();
        self.kept.retain(|kept| kept.bid.machine != bid.machine);
        self.kept.push(Kept {
            bid,
            revision,
            link,
            answer: Some(answer),
        });
        outcome
    }

    pub(super) fn bids(&self) -> Vec<Bid> {
        self.kept.iter().map(|kept| kept.bid.clone()).collect()
    }

    /// Answer `machine`'s bid no more, since its call stopped waiting: the
    /// machine bids again for its answer.
    pub(super) fn unanswered(&mut self, machine: &MemberId) {
        let kept = self.kept.iter_mut();
        for kept in kept.filter(|kept| &kept.bid.machine == machine) {
            kept.answer = None;
        }
    }

    /// Take out the bid of `machine`, answering it lost where its call still
    /// waits; whether no bid is left.
    pub(super) fn withdraw(&mut self, machine: &MemberId) -> bool {
        self.withdraw_where(|bid, _| &bid.machine == machine)
    }

    /// Take out the bids of `machine` that came on `link`, answering each
    /// lost where its call still waits; whether no bid is left.
    pub(super) fn withdraw_link(&mut self, machine: &MemberId, link: u64) -> bool {
        self.withdraw_where(|bid, came_on| &bid.machine == machine && came_on == Some(link))
    }

    /// Take out the bids made under a blocker revision other than
    /// `revision`, answering each lost where its call still waits.
    pub(super) fn withdraw_older(&mut self, revision: u64) {
        let (withdrawn, kept): (Vec<Kept>, Vec<Kept>) = (std::mem::take(&mut self.kept))
            .into_iter()
            .partition(|kept| kept.revision != revision);
        self.kept = kept;
        lose(withdrawn);
    }

    /// Take out the bids that `leaves` picks by the bid and the link it came
    /// on, answering each lost where its call still waits; whether no bid is
    /// left.
    pub(super) fn withdraw_where(&mut self, leaves: impl Fn(&Bid, Option<u64>) -> bool) -> bool {
        let (withdrawn, kept): (Vec<Kept>, Vec<Kept>) = (std::mem::take(&mut self.kept))
            .into_iter()
            .partition(|kept| leaves(&kept.bid, kept.link));
        self.kept = kept;
        lose(withdrawn);
        self.kept.is_empty()
    }

    /// Answer each bid: `winner` wins `task`, where the hub granted it one,
    /// and every other bid loses.
    pub(super) fn answer(self, winner: Option<&MemberId>, task: Option<PooledTask>) {
        let mut task = task;
        for kept in self.kept {
            let outcome = match winner == Some(&kept.bid.machine) {
                true => won_or_lost(task.take()),
                false => BidOutcome::Lost,
            };
            // A bidder that stopped waiting asks again, and its grant stands.
            if let Some(answer) = kept.answer {
                let _ = answer.send(outcome);
            }
        }
    }
}

/// Answer each of `withdrawn` lost where its call still waits.
fn lose(withdrawn: Vec<Kept>) {
    for answer in withdrawn.into_iter().filter_map(|kept| kept.answer) {
        let _ = answer.send(BidOutcome::Lost);
    }
}

pub(super) fn won_or_lost(task: Option<PooledTask>) -> BidOutcome {
    match task {
        Some(task) => BidOutcome::Won {
            task: Box::new(task),
        },
        None => BidOutcome::Lost,
    }
}

#[cfg(test)]
mod tests;
