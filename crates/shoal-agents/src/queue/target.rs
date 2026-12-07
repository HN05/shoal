//! The target set: the work that should hold the machine's memory, which
//! running and waiting work take in rank order. Waiting work that fits may
//! start, and running work that does not gives its memory back.
//! `docs/design/queue.md` gives the rules and why.
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_schedule::rank::Band;

/// Running work that gives its memory back when it falls out of the target
/// set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giver {
    pub work: Giving,
    pub band: Band,
    /// What it holds now and has yet to use.
    pub cost: u64,
}

/// How running work gives its memory back.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Giving {
    /// An idle agent, which goes to sleep.
    Agent(ExecutionId),
    /// A `shoal run` command, which stops until it fits again.
    Run(QueueEntryId),
}

/// The memory the target set has left, as admission walks the waiting
/// entries in rank order.
#[derive(Debug)]
pub struct Budget {
    /// What is left for waiting work, below nothing once givers took more
    /// than the budget held, which only an overrun from before allows.
    left: i128,
    /// The overrun of running work's reservations past the free memory,
    /// which givers keep as they ran with it, and no waiting work gets.
    overrun: i128,
    /// The bytes beyond the granted claims that admission needs free, one
    /// per claim, as it needs more than an estimate free; givers placed
    /// after them leave these too.
    headroom: i128,
    /// The givers not yet placed, the next first.
    givers: std::collections::VecDeque<Giver>,
    /// The givers that keep their memory so far, in the order placed.
    placed: Vec<Giver>,
    displaced: Vec<Giver>,
}

impl Budget {
    /// A budget of the `free` memory, less the `deficit` by which running
    /// work's reservations pass what is free, and what the `givers`, in
    /// stop order, hold. Of the givers of one band, those that lose least
    /// by a stop give their memory back first.
    pub fn new((free, deficit): (u64, u64), mut givers: Vec<Giver>) -> Self {
        let held = (givers.iter().map(|giver| i128::from(giver.cost))).sum::<i128>();
        givers.reverse();
        givers.sort_by_key(|giver| std::cmp::Reverse(giver.band));
        Self {
            left: i128::from(free) + held - i128::from(deficit),
            overrun: i128::from(deficit),
            headroom: 0,
            givers: givers.into(),
            placed: Vec::new(),
            displaced: Vec::new(),
        }
    }

    /// Take `cost` for a waiting entry of `band`, after the givers of its
    /// band and above, which work of its band never takes memory from. As
    /// admission, it needs more than `cost` left. A schedule may put a
    /// lower band first, so a claim takes back what givers below its band
    /// kept, where that lets it fit. Fails with what is left when it does
    /// not fit, so lower-ranked work may take that.
    pub fn claim(&mut self, band: Band, cost: u64) -> Result<(), u64> {
        self.place_givers(|giver| giver.band >= band);
        let cost = i128::from(cost);
        if cost >= self.left && !self.take_back(band, cost) {
            return Err(self.left());
        }
        self.left -= cost;
        self.headroom += 1;
        Ok(())
    }

    /// Have the placed givers below `band` fall out, those of the lowest
    /// band and least loss first, until more than `cost` is left, where
    /// all of them together leave that much; returns whether they do.
    fn take_back(&mut self, band: Band, cost: i128) -> bool {
        let below = (self.placed.iter())
            .filter(|giver| giver.band < band)
            .map(|giver| i128::from(giver.cost))
            .sum::<i128>();
        if self.left + below <= cost {
            return false;
        }
        while self.left <= cost {
            let next = (self.placed.iter().enumerate().rev())
                .filter(|(_, giver)| giver.band < band)
                .min_by_key(|(_, giver)| giver.band)
                .map(|(at, _)| at);
            let Some(at) = next else {
                return false;
            };
            let giver = self.placed.remove(at);
            self.left += i128::from(giver.cost);
            self.displaced.push(giver);
        }
        true
    }

    /// Take all that is left for a waiting entry of `band`, as the first
    /// start that does not fit does, which starts even where nothing is
    /// left. The givers below its band that an earlier claim placed fall
    /// out too, as those not yet placed will.
    pub fn claim_all(&mut self, band: Band) {
        self.place_givers(|giver| giver.band >= band);
        let (below, kept) = (std::mem::take(&mut self.placed).into_iter())
            .partition::<Vec<_>, _>(|giver| giver.band < band);
        self.placed = kept;
        self.displaced.extend(below);
        self.left = self.left.min(0);
    }

    /// The givers that fall out of the target set, which give their memory
    /// back.
    pub fn displaced(mut self) -> Vec<Giver> {
        self.place_givers(|_| true);
        self.displaced
    }

    fn left(&self) -> u64 {
        u64::try_from(self.left.max(0)).unwrap_or(u64::MAX)
    }

    /// Place the next givers while `placing` takes them: each keeps its
    /// memory where it fits, the overrun it ran with counted, and falls
    /// out otherwise.
    fn place_givers(&mut self, placing: impl Fn(&Giver) -> bool) {
        while let Some(giver) = self.givers.pop_front() {
            if !placing(&giver) {
                self.givers.push_front(giver);
                return;
            }
            let cost = i128::from(giver.cost);
            match cost <= self.left - self.headroom + self.overrun {
                true => {
                    self.left -= cost;
                    self.placed.push(giver);
                }
                false => self.displaced.push(giver),
            }
        }
    }
}

/// The `claimants`, each with its band, that rank above `band`: those a
/// giver of that band gives way to, of which only the work of a higher band
/// takes memory from it.
pub fn claimants_above(claimants: &[(QueueEntryId, Band)], band: Band) -> Vec<QueueEntryId> {
    (claimants.iter())
        .filter(|(_, claimant)| *claimant > band)
        .map(|(id, _)| id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
