//! The target set: the work that should hold the machine's memory, which
//! running and waiting work take in rank order. Waiting work that fits may
//! start, and running work that does not gives its memory back.
//! `docs/design/queue.md` gives the rules and why.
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

/// Running work that gives its memory back when it falls out of the target
/// set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giver {
    pub work: Giving,
    pub band: Band,
    /// What it holds now and has yet to use, beside its margin, in each
    /// step ahead.
    pub cost: Profile,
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
            cost: Profile::flat(cost),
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

/// The memory the target set has left in each step ahead, as admission
/// walks the waiting entries in rank order.
#[derive(Debug, Clone)]
pub struct Budget {
    /// What is left for waiting work, below nothing once givers took more
    /// than the budget held, which only an overrun from before allows.
    left: Left,
    /// The overrun of running work's reservations past the free memory,
    /// which givers keep as they ran with it, and no waiting work gets.
    overrun: i128,
    /// The bytes beyond the granted claims that admission needs free, one
    /// per claim, as it needs more than an estimate free; givers placed
    /// after them leave these too.
    headroom: i128,
    /// How far the claims of waiting work may run past what is left.
    allowance: Overrun,
    /// What the running work's predicted curves leave beyond its
    /// reservations, which `left` holds and what is kept free leaves out.
    relief: Profile,
    /// The givers not yet placed, the next first.
    givers: std::collections::VecDeque<Giver>,
    /// The givers that keep their memory so far, in the order placed.
    placed: Vec<Giver>,
    /// The givers a guard keeps for the rest of the pass, whatever claims
    /// them.
    kept: Vec<Giver>,
    displaced: Vec<Giver>,
    /// The margins the budget reserves, pooled, against the running builds'
    /// pool that its free memory already left out.
    reserve: Reserve,
    /// The bytes beside what is left that only builds may claim in each
    /// step ahead, which swap on disk frees by holding what the running
    /// builds have yet to use.
    builds_only: Left,
}

/// What a claim takes of the target set: its central prediction in each
/// step ahead, and the margin it adds to the reserve's pool.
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

/// What the target set fills: the `free` memory, the `deficit` by which
/// running work's reservations pass what is free, what the running work's
/// predicted curves leave beyond its reservations in each step ahead,
/// `relief`, how far waiting work may run past what is left,
/// `allowance`, and the bytes beside the free memory that only builds may
/// claim, `builds_only`.
#[derive(Debug, Clone, Default)]
pub struct BudgetRoom {
    pub free: u64,
    pub deficit: u64,
    pub relief: Profile,
    pub allowance: Overrun,
    pub builds_only: u64,
}

impl Budget {
    /// A budget of `room` and what the `givers`, in stop order, hold. Of
    /// the givers of one band, those that lose least by a stop give their
    /// memory back first.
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

    /// The budget beside running builds whose margins pool into `pool`, of
    /// which the givers' margins give back what the pool loses without
    /// them.
    pub fn pooled(mut self, pool: u64) -> Self {
        let givers = self.givers.iter().map(|giver| giver.margin);
        self.reserve = Reserve::without(pool, givers);
        self.left.add_flat(self.reserve.spare());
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

    /// Keep the memory of every giver whose pause or stop would not pay
    /// for a claim of work expected to take `runs_for`, none while that is
    /// unknown or the work holds its memory without end, for the rest of
    /// the pass.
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

    /// Take `cost` for a waiting entry of `band`, after the givers of its
    /// band and above, which work of its band never takes memory from. As
    /// admission, it needs more than `cost` left in every step, or no less
    /// than the allowance lets it. A schedule may put a lower band first,
    /// so a claim takes back what givers below its band kept, where that
    /// lets it fit. Fails with the least left in a step when it does not
    /// fit, so lower-ranked work may take that.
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

    /// Take `cost` for a build of `band` as [`Self::claim_guarded`] does,
    /// drawing on the bytes only builds may claim.
    pub fn claim_build_guarded(
        &mut self,
        band: Band,
        cost: impl Into<Cost>,
        runs_for: Option<Duration>,
    ) -> Result<(), u64> {
        self.drawing_builds_only(|budget| budget.claim_guarded(band, cost, runs_for))
    }

    /// Whether a won build's claim would displace running work, as
    /// [`Self::claim_displaces`] answers it, drawing on the bytes only
    /// builds may claim. Changes nothing.
    pub fn claim_build_displaces(
        &self,
        claim: (Band, Cost),
        runs_for: Option<Duration>,
        first: bool,
    ) -> Result<bool, u64> {
        (self.clone()).drawing_builds_only(|pooled| pooled.claim_displaces(claim, runs_for, first))
    }

    /// Take `cost` for a pooled build's bid as [`Self::claim_free`] does,
    /// drawing on the bytes only builds may claim. One that does not fit
    /// takes those bytes too.
    pub fn claim_build_free(&mut self, cost: impl Into<Cost>) {
        if !self.drawing_builds_only(|budget| budget.claim_free(cost)) {
            self.builds_only.take_all();
        }
    }

    /// Run `claim` against what is left and the bytes only builds may
    /// claim together. Those bytes give up, in each step, what the claim
    /// took of the two, up to all they hold, so a shortfall from before
    /// stays in what is left.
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

    /// The least, over the steps ahead, of the bytes only builds may claim
    /// that no claim has drawn on.
    pub fn builds_only(&self) -> u64 {
        bytes(self.builds_only.least())
    }

    /// What `cost` takes of what is left in each step, its margin beside
    /// what the reserve holds now.
    fn needs(&self, cost: &Cost) -> Profile {
        let margin = self.reserve.cost_of([cost.margin]);
        cost.central.plus(&Profile::flat(bytes(margin)))
    }

    /// Whether `cost` fits what is left, as the allowance lets it.
    fn fits(&self, cost: &Cost) -> bool {
        self.left.fits(&self.needs(cost), self.allowance)
    }

    /// Take `cost` from what is left, its margin into the reserve.
    fn take(&mut self, cost: &Cost) {
        self.left.sub(&cost.central);
        let margin = self.reserve.add([cost.margin]);
        self.left.add_flat(-margin);
    }

    /// What a claim of `cost` for work of `band` expected to take
    /// `runs_for` needs once it has guarded and placed the givers it keeps,
    /// as [`Self::claim_guarded`] checks it before it displaces any.
    pub fn needs_beside(&self, band: Band, cost: Cost, runs_for: Option<Duration>) -> u64 {
        let mut placed = self.clone();
        placed.guard(runs_for);
        placed.place_givers(|giver| giver.band >= band);
        placed.needs(&cost).highest()
    }

    /// Take `cost` for a pooled start's bid from what is left once every
    /// giver keeps its memory, so the bid displaces nothing. One that does
    /// not fit there takes all that is left, which keeps that room from the
    /// entries after it. Returns whether it fit.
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

    /// Have the placed givers below `band` fall out, those of the lowest
    /// band and least loss first, until `cost` fits, where all of them
    /// together let it; returns whether they do. Each giver's margin that
    /// leaves the reserve makes `cost`'s margin add more to what stays.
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

    /// Take all that is left for a waiting entry of `band`, as the first
    /// start that does not fit does, which starts even where nothing is
    /// left. The givers below its band that an earlier claim placed fall
    /// out too, as those not yet placed will.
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

    /// Whether the claim of `cost` for work of `band` expected to take
    /// `runs_for` that a won pooled task makes would have running work give
    /// its memory back that keeps it without the claim: it claims as
    /// [`Self::claim_guarded`] does, or takes all that is left where `first`
    /// lets work that does not fit start. Fails with what is left where
    /// neither holds. Changes nothing.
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

    /// The givers that fall out of the target set, which give their memory
    /// back.
    pub fn displaced(mut self) -> Vec<Giver> {
        self.place_givers(|_| true);
        self.displaced
    }

    /// The least left in a step once every giver not yet placed keeps its
    /// memory too: what is free beside the running work, before any of it
    /// gives memory back. Running work counts at one number in it, as the
    /// bookings that read it add each ending build's whole count back.
    pub fn kept_free(&self) -> i128 {
        let mut left = self.left.clone();
        left.sub(&self.relief);
        self.givers.iter().for_each(|giver| left.sub(&giver.cost));
        let margins = self.givers.iter().map(|giver| giver.margin);
        left.add_flat(-self.reserve.cost_of(margins));
        left.least()
    }

    /// The least left in a step beside the claims so far, the bytes only
    /// builds may claim included, before the givers not yet placed keep
    /// their memory or give it back: the most a build ranked below them
    /// all may take.
    pub fn left_beside_claims(&self) -> i128 {
        let mut left = self.left.plus(&self.builds_only);
        left.sub(&self.relief);
        left.least()
    }

    fn left(&self) -> u64 {
        bytes(self.left.least())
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

/// `bytes`, none where it is below nothing.
fn bytes(bytes: i128) -> u64 {
    u64::try_from(bytes.max(0)).unwrap_or(u64::MAX)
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
/// can and the machine's room for paused commands, `swap` bytes, still
/// takes what it holds in RAM, as `holds` reads it, and stops otherwise;
/// each idle agent sleeps.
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

/// Whether `swap` bytes of room for paused commands take a command that
/// holds `holds` bytes in RAM. None does without room, as beside zram, or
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
