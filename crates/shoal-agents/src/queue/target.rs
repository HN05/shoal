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
    left: u64,
    /// The givers not yet placed, the next first.
    givers: std::collections::VecDeque<Giver>,
    displaced: Vec<Giver>,
}

impl Budget {
    /// A budget of the `free` memory, less the `deficit` by which running
    /// work's reservations pass what is free, and what the `givers`, in
    /// stop order, hold. Of the givers of one band, those that lose least
    /// by a stop give their memory back first.
    pub fn new((free, deficit): (u64, u64), mut givers: Vec<Giver>) -> Self {
        let held = (givers.iter().map(|giver| giver.cost)).fold(0, u64::saturating_add);
        givers.reverse();
        givers.sort_by_key(|giver| std::cmp::Reverse(giver.band));
        Self {
            left: free.saturating_add(held).saturating_sub(deficit),
            givers: givers.into(),
            displaced: Vec::new(),
        }
    }

    /// Take `cost` for a waiting entry of `band`, after the givers of its
    /// band and above, which work of its band never takes memory from.
    /// Fails with what is left when it does not fit, so lower-ranked work
    /// may take that.
    pub fn claim(&mut self, band: Band, cost: u64) -> Result<(), u64> {
        self.place_givers(|giver| giver.band >= band);
        match cost <= self.left {
            true => {
                self.left -= cost;
                Ok(())
            }
            false => Err(self.left),
        }
    }

    /// The givers that fall out of the target set, which give their memory
    /// back.
    pub fn displaced(mut self) -> Vec<Giver> {
        self.place_givers(|_| true);
        self.displaced
    }

    /// Place the next givers while `placing` takes them: each keeps its
    /// memory where it fits, and falls out otherwise.
    fn place_givers(&mut self, placing: impl Fn(&Giver) -> bool) {
        while let Some(giver) = self.givers.pop_front() {
            if !placing(&giver) {
                self.givers.push_front(giver);
                return;
            }
            match giver.cost <= self.left {
                true => self.left -= giver.cost,
                false => self.displaced.push(giver),
            }
        }
    }
}

#[cfg(test)]
mod tests;
