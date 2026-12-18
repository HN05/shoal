use shoal_curves::Profile;

use crate::capacity::{self, JobCost, Room, Unfit};
use crate::model::HeldBy;
use crate::queue::target::{Left, Overrun};

/// What measured memory and disk leave for the starts of one admission
/// pass, as each start it admits takes its share.
pub(super) struct Rooms {
    agent: Room,
    /// What is left for a job's, a command's or a seed build's start.
    measured: Room,
    /// What `measured` leaves in each step ahead, with what the running
    /// work's predicted curves leave beyond their reservations, where it
    /// leaves a number of bytes.
    ahead: Option<Left>,
    /// How far a command's or seed build's start may run past `ahead`.
    allowance: Overrun,
    /// Whether the pass waits for the next reading after a start, as it does
    /// while it reads memory.
    paced: bool,
    /// Whether the pass admitted a start. Paced, no agent or job starts
    /// beside it, since the reading predates it.
    started: bool,
    /// Whether the pass admitted an agent or a job. Paced, no command starts
    /// beside it, since commands' room counts its memory only once the next
    /// pass reads it.
    unmeasured: bool,
}

impl Rooms {
    /// Rooms filled one start a pass where `paced`, or else start by start,
    /// where the running work's predicted curves leave `relief` beyond
    /// their reservations and a start may run past what is left by
    /// `allowance`.
    pub(super) fn new(
        (agent, measured): (Room, Room),
        (relief, allowance): (&Profile, Overrun),
        paced: bool,
    ) -> Self {
        let ahead = match measured {
            Room::Free {
                memory, deficit, ..
            } => {
                let mut ahead = Left::flat(i128::from(memory) - i128::from(deficit));
                ahead.add(relief);
                Some(ahead)
            }
            _ => None,
        };
        Self {
            agent,
            measured,
            ahead,
            allowance,
            paced,
            started: false,
            unmeasured: false,
        }
    }

    pub(super) fn fits_agent(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.agent.fits_agent()
    }

    pub(super) fn fits_job(&self, cost: JobCost) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.measured.fits_job(cost)
    }

    /// A grant already claimed its memory. A bid that displaces work
    /// can use the memory only a win frees.
    pub(super) fn fits_agent_without_more_memory(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.agent.fits_without_more_memory()
    }

    /// What holds back the bid for a job that fits only by displacing
    /// running work, as for an agent's start.
    pub(super) fn fits_displacing_job_bid(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.measured.fits_without_more_memory()
    }

    /// Whether a command or seed build expected to use `expected`, and to
    /// hold `profile` in each step from its start, fits, or an agent's
    /// start while its estimate is unknown.
    pub(super) fn fits_command(
        &self,
        expected: Option<u64>,
        profile: &Profile,
    ) -> Result<(), Unfit> {
        if self.paced && self.unmeasured {
            return Err(None);
        }
        match (&self.ahead, expected) {
            (Some(ahead), Some(needed)) => match ahead.fits(profile, self.allowance) {
                true => Ok(()),
                false => Err(Some(HeldBy::Memory {
                    needed,
                    left: u64::try_from(ahead.least().max(0)).unwrap_or(u64::MAX),
                    whole_machine: false,
                })),
            },
            _ => self.measured.fits_measured(expected),
        }
    }

    pub(super) fn measured_left(&self) -> Option<u64> {
        if self.paced && self.unmeasured {
            return None;
        }
        match self.measured {
            Room::Free { memory, .. } => Some(memory),
            Room::Unhealthy { .. } => Some(0),
            _ => None,
        }
    }

    /// Whether a job, command or seed build of `footprint`, where it is
    /// known, fits beside memory outside Shoal's work, and the bytes it may
    /// use where only its margin giving way lets it.
    pub(super) fn fits_beside_outside(
        &self,
        footprint: Option<capacity::Footprint>,
    ) -> Result<Option<u64>, Unfit> {
        self.measured.fits_beside_outside(footprint)
    }

    /// Take a start expected to use `memory`, or an agent's start without
    /// it, from both rooms, where it holds `profile` in each step from its
    /// start, else what it is expected to use throughout. `slotted` says it
    /// is an agent or a job.
    pub(super) fn start(
        &mut self,
        (memory, profile): (Option<u64>, Option<&Profile>),
        slotted: bool,
    ) {
        self.agent = self.agent.clone().after_start(memory);
        self.measured = self.measured.clone().after_start(memory);
        self.ahead = match (self.ahead.take(), &self.measured) {
            (Some(mut ahead), Room::Free { agent, .. }) => {
                let flat = Profile::flat(memory.unwrap_or(*agent));
                ahead.sub(profile.unwrap_or(&flat));
                Some(ahead)
            }
            _ => None,
        };
        self.started = true;
        self.unmeasured |= slotted;
    }

    /// What holds back an agent or a job beside the pass's starts.
    fn beside_starts(&self) -> Result<(), Unfit> {
        match self.paced && self.started {
            true => Err(None),
            false => Ok(()),
        }
    }
}

/// What holds back a light agent in `room`: only a critical or missing
/// reading, or low disk beside running work.
pub(super) fn light_hold(room: &Room) -> Unfit {
    match room {
        capacity::Room::Held(held) => Some(held.clone()),
        _ => None,
    }
}
