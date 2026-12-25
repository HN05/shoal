use shoal_curves::Profile;
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_protocol::rank::Band;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use reserve::Reserve;

mod left;
mod reserve;
pub use left::{Left, Overrun};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giver {
    pub work: Giving,
    pub band: Band,
    pub cost: Profile,
    /// The running builds' pooled reserve holds this, so giving the memory back
    /// frees only what that releases of the pool.
    pub margin: u64,
    /// `None` while that is unknown, and once it ran past its prediction.
    pub ends_in: Option<Duration>,
    pub settling: bool,
}

impl Giver {
    pub fn new(work: Giving, band: Band, cost: u64) -> Self {
        Self {
            work,
            band,
            cost: Profile::flat(cost),
            margin: 0,
            ends_in: None,
            settling: false,
        }
    }

    /// Whether giving its memory back would not pay for a claim of work
    /// expected to take `runs_for`.
    fn guarded(&self, runs_for: Option<Duration>) -> bool {
        let ends_first = (self.ends_in)
            .is_some_and(|ends_in| runs_for.is_none_or(|runs_for| ends_in < runs_for));
        self.settling || ends_first
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Giving {
    Agent(ExecutionId),
    Run(QueueEntryId),
}

#[derive(Debug, Clone)]
pub struct Budget {
    /// Below nothing only where an earlier overrun has givers take more than
    /// the budget held.
    left: Left,
    /// The running work's reservations past the free memory. Givers keep it as
    /// they ran with it, and no waiting work gets it.
    overrun: i128,
    /// Admission needs more than an estimate free, so each granted claim adds
    /// one byte.
    headroom: i128,
    allowance: Overrun,
    relief: Profile,
    givers: std::collections::VecDeque<Giver>,
    placed: Vec<Giver>,
    /// A guard keeps these for the rest of the pass, whatever claims them.
    kept: Vec<Giver>,
    displaced: Vec<Giver>,
    reserve: Reserve,
    /// Swap on disk frees these by holding what the running builds have yet to
    /// use.
    builds_only: Left,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cost {
    pub central: Profile,
    pub margin: u64,
}

impl From<u64> for Cost {
    fn from(bytes: u64) -> Self {
        Profile::flat(bytes).into()
    }
}

impl From<Profile> for Cost {
    fn from(central: Profile) -> Self {
        Self { central, margin: 0 }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BudgetRoom {
    pub free: u64,
    pub deficit: u64,
    pub relief: Profile,
    pub allowance: Overrun,
    pub builds_only: u64,
}

impl Budget {
    pub fn new(room: &BudgetRoom, mut givers: Vec<Giver>) -> Self {
        let mut left = Left::flat(i128::from(room.free) - i128::from(room.deficit));
        left.add(&room.relief);
        givers.iter().for_each(|giver| left.add(&giver.cost));
        givers.reverse();
        givers.sort_by_key(|giver| std::cmp::Reverse(giver.band));
        Self {
            left,
            overrun: i128::from(room.deficit),
            headroom: 0,
            allowance: room.allowance,
            relief: room.relief.clone(),
            givers: givers.into(),
            placed: Vec::new(),
            kept: Vec::new(),
            displaced: Vec::new(),
            reserve: Reserve::default(),
            builds_only: Left::flat(i128::from(room.builds_only)),
        }
    }

    pub fn pooled(mut self, pool: u64) -> Self {
        let givers = self.givers.iter().map(|giver| giver.margin);
        self.reserve = Reserve::without(pool, givers);
        self.left.add_flat(self.reserve.spare());
        self
    }

    /// A claim that takes its memory keeps the guarded givers for the rest of
    /// the pass, since it fit beside them. One that does not fit leaves them to
    /// later claims.
    pub fn claim_guarded(
        &mut self,
        band: Band,
        cost: impl Into<Cost>,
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

    pub fn guard(&mut self, runs_for: Option<Duration>) {
        let (kept, givers): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.givers).into_iter())
            .partition(|giver| giver.guarded(runs_for));
        self.givers = givers.into();
        kept.iter().for_each(|giver| self.left.sub(&giver.cost));
        let margins = self.reserve.add(kept.iter().map(|giver| giver.margin));
        self.left.add_flat(-margins);
        self.kept.extend(kept);
        let (kept, placed): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.placed).into_iter())
            .partition(|giver| giver.guarded(runs_for));
        self.placed = placed;
        self.kept.extend(kept);
    }

    /// Fails with the least left in a step, which lower-ranked work may take. A
    /// schedule may put a lower band first, so a claim takes back what givers
    /// below its band kept.
    pub fn claim(&mut self, band: Band, cost: impl Into<Cost>) -> Result<(), u64> {
        let cost = cost.into();
        self.place_givers(|giver| giver.band >= band);
        if !self.fits(&cost) && !self.take_back(band, &cost) {
            return Err(self.left());
        }
        self.take(&cost);
        self.headroom += 1;
        Ok(())
    }

    pub fn claim_build_guarded(
        &mut self,
        band: Band,
        cost: impl Into<Cost>,
        runs_for: Option<Duration>,
    ) -> Result<(), u64> {
        self.drawing_builds_only(|budget| budget.claim_guarded(band, cost, runs_for))
    }

    pub fn claim_build_displaces(
        &self,
        claim: (Band, Cost),
        runs_for: Option<Duration>,
        first: bool,
    ) -> Result<bool, u64> {
        (self.clone()).drawing_builds_only(|pooled| pooled.claim_displaces(claim, runs_for, first))
    }

    pub fn claim_build_free(&mut self, cost: impl Into<Cost>) {
        if !self.drawing_builds_only(|budget| budget.claim_free(cost)) {
            self.builds_only.take_all();
        }
    }

    /// A shortfall from before stays in what is left.
    fn drawing_builds_only<T>(&mut self, claim: impl FnOnce(&mut Self) -> T) -> T {
        let pool = std::mem::replace(&mut self.builds_only, Left::flat(0));
        let before = self.left.plus(&pool);
        self.left = before.clone();
        let claimed = claim(self);
        let drawn = pool.share_of(&before.minus(&self.left));
        let rest = pool.minus(&drawn);
        self.left = self.left.minus(&rest);
        self.builds_only = rest;
        claimed
    }

    pub fn builds_only(&self) -> u64 {
        bytes(self.builds_only.least())
    }

    fn needs(&self, cost: &Cost) -> Profile {
        let margin = self.reserve.cost_of([cost.margin]);
        cost.central.plus(&Profile::flat(bytes(margin)))
    }

    fn fits(&self, cost: &Cost) -> bool {
        self.left.fits(&self.needs(cost), self.allowance)
    }

    fn take(&mut self, cost: &Cost) {
        self.left.sub(&cost.central);
        let margin = self.reserve.add([cost.margin]);
        self.left.add_flat(-margin);
    }

    pub fn needs_beside(&self, band: Band, cost: Cost, runs_for: Option<Duration>) -> u64 {
        let mut placed = self.clone();
        placed.guard(runs_for);
        placed.place_givers(|giver| giver.band >= band);
        placed.needs(&cost).highest()
    }

    /// A bid displaces nothing. One that does not fit takes all that is left,
    /// which keeps that room from the entries after it.
    pub fn claim_free(&mut self, cost: impl Into<Cost>) -> bool {
        let cost = cost.into();
        self.place_givers(|_| true);
        let fits = self.fits(&cost);
        match fits {
            true => self.take(&cost),
            false => self.left.take_all(),
        }
        self.headroom += 1;
        fits
    }

    /// Each giver's margin that leaves the reserve makes `cost`'s margin add
    /// more to what stays.
    fn take_back(&mut self, band: Band, cost: &Cost) -> bool {
        let below: Vec<&Giver> = (self.placed.iter())
            .filter(|giver| giver.band < band)
            .collect();
        let mut without = self.reserve;
        let gained = without.remove(below.iter().map(|giver| giver.margin));
        let needs = (cost.central).plus(&Profile::flat(bytes(without.cost_of([cost.margin]))));
        let mut freed = self.left.clone();
        below.iter().for_each(|giver| freed.add(&giver.cost));
        freed.add_flat(gained);
        if !freed.fits(&needs, self.allowance) {
            return false;
        }
        while !self.fits(cost) {
            let next = (self.placed.iter().enumerate().rev())
                .filter(|(_, giver)| giver.band < band)
                .min_by_key(|(_, giver)| giver.band)
                .map(|(at, _)| at);
            let Some(at) = next else {
                return false;
            };
            let giver = self.placed.remove(at);
            self.left.add(&giver.cost);
            let margin = self.reserve.remove([giver.margin]);
            self.left.add_flat(margin);
            self.displaced.push(giver);
        }
        true
    }

    /// The first start that does not fit starts even where nothing is left.
    pub fn claim_all(&mut self, band: Band) {
        self.place_givers(|giver| giver.band >= band);
        let (below, kept) = (std::mem::take(&mut self.placed).into_iter())
            .partition::<Vec<_>, _>(|giver| giver.band < band);
        self.placed = kept;
        self.reserve.remove(below.iter().map(|giver| giver.margin));
        self.displaced.extend(below);
        self.left.take_all();
        self.builds_only.take_all();
    }

    /// Fails with what is left where the claim neither fits nor is `first`.
    pub fn claim_displaces(
        &self,
        (band, cost): (Band, Cost),
        runs_for: Option<Duration>,
        first: bool,
    ) -> Result<bool, u64> {
        let mut won = self.clone();
        if let Err(left) = won.claim_guarded(band, cost.clone(), runs_for) {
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

    pub fn displaced(mut self) -> Vec<Giver> {
        self.place_givers(|_| true);
        self.displaced
    }

    /// Running work counts at one number, as the bookings that read this add
    /// each ending build's whole count back.
    pub fn kept_free(&self) -> i128 {
        let mut left = self.left.clone();
        left.sub(&self.relief);
        self.givers.iter().for_each(|giver| left.sub(&giver.cost));
        let margins = self.givers.iter().map(|giver| giver.margin);
        left.add_flat(-self.reserve.cost_of(margins));
        left.least()
    }

    pub fn left_beside_claims(&self) -> i128 {
        let mut left = self.left.plus(&self.builds_only);
        left.sub(&self.relief);
        left.least()
    }

    fn left(&self) -> u64 {
        bytes(self.left.least())
    }

    fn place_givers(&mut self, placing: impl Fn(&Giver) -> bool) {
        while let Some(giver) = self.givers.pop_front() {
            if !placing(&giver) {
                self.givers.push_front(giver);
                return;
            }
            let margin = self.reserve.cost_of([giver.margin]);
            let cost = giver.cost.plus(&Profile::flat(bytes(margin)));
            match self.left.holds(&cost, self.headroom - self.overrun) {
                true => {
                    self.left.sub(&giver.cost);
                    let margin = self.reserve.add([giver.margin]);
                    self.left.add_flat(-margin);
                    self.placed.push(giver);
                }
                false => self.displaced.push(giver),
            }
        }
    }
}

fn bytes(bytes: i128) -> u64 {
    u64::try_from(bytes.max(0)).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandHold {
    pub resident: u64,
    pub pausable: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct GiveBack {
    pub pauses: Vec<QueueEntryId>,
    pub stops: Vec<StoppedRun>,
    pub sleeps: HashMap<ExecutionId, Vec<QueueEntryId>>,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedRun {
    pub id: QueueEntryId,
    pub by: Option<QueueEntryId>,
}

fn displacer(claimants: &[(QueueEntryId, Band)], band: Band) -> Option<QueueEntryId> {
    (claimants.iter())
        .find(|(_, claimant)| *claimant > band)
        .or(claimants.first())
        .map(|(id, _)| id.clone())
}

/// `holds` is 0 before the command reported what it holds, which a pause might
/// not free.
pub fn swap_takes(holds: u64, swap: u64) -> bool {
    swap > 0 && holds > 0 && holds <= swap
}

pub fn claimants_above(claimants: &[(QueueEntryId, Band)], band: Band) -> Vec<QueueEntryId> {
    (claimants.iter())
        .filter(|(_, claimant)| *claimant > band)
        .map(|(id, _)| id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
