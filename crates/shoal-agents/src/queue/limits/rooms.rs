use shoal_curves::Profile;

use crate::capacity::{self, AgentRoom, JobCost, Room, Unfit};
use crate::model::HeldBy;
use crate::queue::target::{Left, Overrun};

pub(super) struct Rooms {
    agent: AgentRoom,
    measured: Room,
    ahead: Option<Left>,
    allowance: Overrun,
    paced: bool,
    /// Paced, no agent or job starts beside it, since the reading predates it.
    started: bool,
    /// Paced, no command starts beside it, since commands' room counts its
    /// memory only once the next pass reads it.
    unmeasured: bool,
}

impl Rooms {
    pub(super) fn new(
        (agent, measured): (AgentRoom, Room),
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
        self.agent.fits()
    }

    pub(super) fn fits_job(&self, cost: JobCost) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.measured.fits_job(cost)
    }

    /// It waits for no memory that only its win frees.
    pub(super) fn fits_displacing_job_bid(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.measured.fits_without_more_memory()
    }

    pub(super) fn fits_command(
        &self,
        expected: Option<u64>,
        profile: &Profile,
    ) -> Result<(), Unfit> {
        if self.paced && self.unmeasured {
            return Err(Unfit::Staggered);
        }
        match (&self.ahead, expected) {
            (Some(ahead), Some(needed)) => match ahead.fits(profile, self.allowance) {
                true => Ok(()),
                false => Err(Unfit::Held(HeldBy::Memory {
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

    pub(super) fn fits_beside_outside(
        &self,
        footprint: Option<capacity::Footprint>,
    ) -> Result<Option<u64>, Unfit> {
        self.measured.fits_beside_outside(footprint)
    }

    /// Its memory counts once a reading holds it.
    pub(super) fn start_agent(&mut self) {
        self.agent = self.agent.clone().after_start();
        self.started = true;
    }

    pub(super) fn start_build(
        &mut self,
        (memory, profile): (Option<u64>, Option<&Profile>),
        job: bool,
    ) {
        self.agent = self.agent.clone().after_start();
        self.measured = self.measured.clone().after_start(memory);
        self.ahead = match (self.ahead.take(), &self.measured) {
            (Some(mut ahead), Room::Free { unestimated, .. }) => {
                let flat = Profile::flat(memory.unwrap_or(*unestimated));
                ahead.sub(profile.unwrap_or(&flat));
                Some(ahead)
            }
            _ => None,
        };
        self.started = true;
        self.unmeasured |= job;
    }

    fn beside_starts(&self) -> Result<(), Unfit> {
        match self.paced && self.started {
            true => Err(Unfit::Staggered),
            false => Ok(()),
        }
    }
}

pub(super) fn light_hold(room: &AgentRoom) -> Option<HeldBy> {
    match room {
        AgentRoom::Held(held) => Some(held.clone()),
        AgentRoom::Staggered | AgentRoom::OneOnly | AgentRoom::Open => None,
    }
}
