//! The target set: the work that should hold the machine's memory, which
//! running and waiting work take in rank order. Waiting work that fits may
//! start, and running work that does not gives its memory back.
//! `docs/design/queue.md` gives the rules and why.
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_protocol::rank::Band;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// Running work that gives its memory back when it falls out of the target
/// set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giver {
    pub work: Giving,
    pub band: Band,
    /// What it holds now and has yet to use, beside its margin.
    pub cost: u64,
    /// What it has yet to use of its margin, which the running builds'
    /// pooled reserve holds: giving its memory back frees only what that
    /// releases of the pool.
    pub margin: u64,
    /// How long until it is predicted to end, none while that is unknown,
    /// and once it ran past that.
    pub ends_in: Option<Duration>,
    /// Whether it started too recently to have shown its size.
    pub settling: bool,
}

impl Giver {
    /// Running work that gives `cost` back, of `band`, whose end nothing
    /// predicts.
    pub fn new(work: Giving, band: Band, cost: u64) -> Self {
        Self {
            work,
            band,
            cost,
            margin: 0,
            ends_in: None,
            settling: false,
        }
    }

    /// Whether giving its memory back would not pay for a claim of work
    /// expected to take `runs_for`, none where that work holds its memory
    /// without end, as an agent does: it started too recently to have
    /// shown its size, or it is predicted to end before that work would.
    fn guarded(&self, runs_for: Option<Duration>) -> bool {
        let ends_first = (self.ends_in)
            .is_some_and(|ends_in| runs_for.is_none_or(|runs_for| ends_in < runs_for));
        self.settling || ends_first
    }
}

/// How running work gives its memory back.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Giving {
    /// An idle agent, which goes to sleep.
    Agent(ExecutionId),
    /// A `shoal run` command, which pauses, or stops where a pause frees
    /// no memory, until it fits again.
    Run(QueueEntryId),
}

/// The memory the target set has left, as admission walks the waiting
/// entries in rank order.
#[derive(Debug, Clone)]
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
    /// The givers a guard keeps for the rest of the pass, whatever claims
    /// them.
    kept: Vec<Giver>,
    displaced: Vec<Giver>,
    /// What the margins of the givers that keep no memory release of the
    /// running builds' pool.
    released: Released,
}

/// The running builds' margins pooled into `pool`, and of those the margins
/// of the givers not placed or displaced, by the sum of their squares:
/// together they release what the pool loses without them.
#[derive(Debug, Clone, Copy, Default)]
struct Released {
    pool: u64,
    giving: u128,
}

impl Released {
    /// What margins whose squares sum to `giving` release of the pool.
    fn by(self, giving: u128) -> i128 {
        let pool = u128::from(self.pool);
        let rest = (pool * pool).saturating_sub(giving).isqrt();
        i128::try_from(pool.saturating_sub(rest)).unwrap_or(i128::MAX)
    }

    fn now(self) -> i128 {
        self.by(self.giving)
    }

    /// What the release loses once `margins` keep their memory.
    fn if_kept(self, margins: impl IntoIterator<Item = u64>) -> i128 {
        self.now() - self.by(self.giving.saturating_sub(squares(margins)))
    }

    /// What the release gains once `margins` give their memory back.
    fn if_given(self, margins: impl IntoIterator<Item = u64>) -> i128 {
        self.by(self.giving.saturating_add(squares(margins))) - self.now()
    }

    fn keep(&mut self, margins: impl IntoIterator<Item = u64>) -> i128 {
        let margins: Vec<u64> = margins.into_iter().collect();
        let lost = self.if_kept(margins.iter().copied());
        self.giving = self.giving.saturating_sub(squares(margins));
        lost
    }

    fn give(&mut self, margins: impl IntoIterator<Item = u64>) -> i128 {
        let margins: Vec<u64> = margins.into_iter().collect();
        let gained = self.if_given(margins.iter().copied());
        self.giving = self.giving.saturating_add(squares(margins));
        gained
    }
}

fn squares(margins: impl IntoIterator<Item = u64>) -> u128 {
    (margins.into_iter()).fold(0, |sum, margin| {
        sum.saturating_add(u128::from(margin) * u128::from(margin))
    })
}

/// The sum of `givers`' costs beside their margins.
fn costs<'a>(givers: impl IntoIterator<Item = &'a Giver>) -> i128 {
    (givers.into_iter())
        .map(|giver| i128::from(giver.cost))
        .sum()
}

impl Budget {
    /// A budget of the `free` memory, less the `deficit` by which running
    /// work's reservations pass what is free, and what the `givers`, in
    /// stop order, hold. Of the givers of one band, those that lose least
    /// by a stop give their memory back first.
    pub fn new((free, deficit): (u64, u64), mut givers: Vec<Giver>) -> Self {
        let held = costs(&givers);
        let released = Released {
            pool: 0,
            giving: squares(givers.iter().map(|giver| giver.margin)),
        };
        givers.reverse();
        givers.sort_by_key(|giver| std::cmp::Reverse(giver.band));
        Self {
            left: i128::from(free) + held - i128::from(deficit),
            overrun: i128::from(deficit),
            headroom: 0,
            givers: givers.into(),
            placed: Vec::new(),
            kept: Vec::new(),
            displaced: Vec::new(),
            released,
        }
    }

    /// The budget beside running builds whose margins pool into `pool`,
    /// which the givers' margins release memory of.
    pub fn pooled(mut self, pool: u64) -> Self {
        self.released.pool = pool;
        self.left += self.released.now();
        self
    }

    /// Take `cost` for a waiting entry of `band` as [`Self::claim`] does,
    /// beside every giver whose pause or stop would not pay for work
    /// expected to take `runs_for`, none while that is unknown or the work
    /// holds its memory without end. A claim that takes its memory keeps
    /// those givers for the rest of the pass, since it fit beside them; one
    /// that does not fit leaves them to later claims.
    pub fn claim_guarded(
        &mut self,
        band: Band,
        cost: u64,
        runs_for: Option<Duration>,
    ) -> Result<(), u64> {
        let unguarded = self.clone();
        self.guard(runs_for);
        let claimed = self.claim(band, cost);
        if claimed.is_err() {
            *self = unguarded;
        }
        claimed
    }

    /// Keep the memory of every giver whose pause or stop would not pay
    /// for a claim of work expected to take `runs_for`, none while that is
    /// unknown or the work holds its memory without end, for the rest of
    /// the pass.
    pub fn guard(&mut self, runs_for: Option<Duration>) {
        let (kept, givers): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.givers).into_iter())
            .partition(|giver| giver.guarded(runs_for));
        self.givers = givers.into();
        self.left -= costs(&kept) + self.released.keep(kept.iter().map(|giver| giver.margin));
        self.kept.extend(kept);
        let (kept, placed): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.placed).into_iter())
            .partition(|giver| giver.guarded(runs_for));
        self.placed = placed;
        self.kept.extend(kept);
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

    /// Take `cost` for a pooled start's bid from what is left once every
    /// giver keeps its memory, so the bid displaces nothing. One that does
    /// not fit there takes all that is left, which keeps that room from the
    /// entries after it.
    pub fn claim_free(&mut self, cost: u64) {
        self.place_givers(|_| true);
        self.left = match i128::from(cost) < self.left {
            true => self.left - i128::from(cost),
            false => self.left.min(0),
        };
        self.headroom += 1;
    }

    /// Have the placed givers below `band` fall out, those of the lowest
    /// band and least loss first, until more than `cost` is left, where
    /// all of them together leave that much; returns whether they do.
    fn take_back(&mut self, band: Band, cost: i128) -> bool {
        let below: Vec<&Giver> = (self.placed.iter())
            .filter(|giver| giver.band < band)
            .collect();
        let below = costs(below.iter().copied())
            + self
                .released
                .if_given(below.iter().map(|giver| giver.margin));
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
            self.left += i128::from(giver.cost) + self.released.give([giver.margin]);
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
        self.released.give(below.iter().map(|giver| giver.margin));
        self.displaced.extend(below);
        self.left = self.left.min(0);
    }

    /// Whether the claim of `cost` for work of `band` expected to take
    /// `runs_for` that a won pooled task makes would have running work give
    /// its memory back that keeps it without the claim: it claims as
    /// [`Self::claim_guarded`] does, or takes all that is left where `first`
    /// lets work that does not fit start. Fails with what is left where
    /// neither holds. Changes nothing.
    pub fn claim_displaces(
        &self,
        (band, cost): (Band, u64),
        runs_for: Option<Duration>,
        first: bool,
    ) -> Result<bool, u64> {
        let mut won = self.clone();
        if let Err(left) = won.claim_guarded(band, cost, runs_for) {
            if !first {
                return Err(left);
            }
            won.guard(runs_for);
            won.claim_all(band);
        }
        let without: HashSet<Giving> = (self.clone().displaced().into_iter())
            .map(|giver| giver.work)
            .collect();
        Ok((won.displaced().iter()).any(|giver| !without.contains(&giver.work)))
    }

    /// The givers that fall out of the target set, which give their memory
    /// back.
    pub fn displaced(mut self) -> Vec<Giver> {
        self.place_givers(|_| true);
        self.displaced
    }

    /// What is left once every giver not yet placed keeps its memory too:
    /// what is free beside the running work, before any of it gives
    /// memory back.
    pub fn kept_free(&self) -> i128 {
        let margins = self.givers.iter().map(|giver| giver.margin);
        self.left - costs(&self.givers) - self.released.if_kept(margins)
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
            let cost = i128::from(giver.cost) + self.released.if_kept([giver.margin]);
            match cost <= self.left - self.headroom + self.overrun {
                true => {
                    self.left -= i128::from(giver.cost) + self.released.keep([giver.margin]);
                    self.placed.push(giver);
                }
                false => self.displaced.push(giver),
            }
        }
    }
}

/// What a displaced command holds in RAM, which a pause pushes to swap,
/// and whether it can pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandHold {
    pub resident: u64,
    pub pausable: bool,
}

/// How the displaced givers give their memory back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GiveBack {
    pub pauses: Vec<QueueEntryId>,
    pub stops: Vec<StoppedRun>,
    /// Each idle agent, with the claimants of a higher band that displaced
    /// it, for the idle sweep to put to sleep.
    pub sleeps: HashMap<ExecutionId, Vec<QueueEntryId>>,
}

/// How the `displaced` givers give their memory back, as admission granted
/// the `claimants`: each command pauses, in the order displaced, where it
/// can and swap on disk, `swap` bytes free, still has room for what it
/// holds in RAM, as `holds` reads it, and stops otherwise; each idle agent
/// sleeps.
pub fn give_back(
    displaced: &[Giver],
    holds: &HashMap<QueueEntryId, CommandHold>,
    mut swap: u64,
    claimants: &[(QueueEntryId, Band)],
) -> GiveBack {
    let mut plan = GiveBack::default();
    for giver in displaced {
        match &giver.work {
            Giving::Run(id) => {
                let hold = holds.get(id).filter(|hold| hold.pausable);
                match hold.filter(|hold| swap_takes(hold.resident, swap)) {
                    Some(hold) => {
                        swap -= hold.resident;
                        plan.pauses.push(id.clone());
                    }
                    None => plan.stops.push(StoppedRun {
                        id: id.clone(),
                        by: displacer(claimants, giver.band),
                    }),
                }
            }
            // Only work of a higher band takes an agent's memory, so its
            // displacement stands while such work lives.
            Giving::Agent(execution) => {
                let above = claimants_above(claimants, giver.band);
                plan.sleeps.insert(execution.clone(), above);
            }
        }
    }
    plan
}

/// A command that stops to give its memory back, with the claimant it
/// gives it to, none where no claimant names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedRun {
    pub id: QueueEntryId,
    pub by: Option<QueueEntryId>,
}

/// The claimant that takes the memory of a giver of `band`: the first of
/// the `claimants`, in rank order, of a higher band, else the first.
fn displacer(claimants: &[(QueueEntryId, Band)], band: Band) -> Option<QueueEntryId> {
    (claimants.iter())
        .find(|(_, claimant)| *claimant > band)
        .or(claimants.first())
        .map(|(id, _)| id.clone())
}

/// Whether swap on disk with `swap` bytes free takes a command that holds
/// `holds` bytes in RAM. None does without eligible swap, as beside zram, or
/// before the command reported what it holds, which a pause might not free.
pub fn swap_takes(holds: u64, swap: u64) -> bool {
    swap > 0 && holds > 0 && holds <= swap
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
