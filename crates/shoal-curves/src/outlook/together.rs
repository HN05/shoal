//! What several runs hold and use together, from how far runs that ran at
//! once were found to miss their forecasts together.
use super::demand::{Band, Demand};
use crate::profile::Profile;

impl Demand {
    /// What the runs of `demands` hold and use together in each step ahead
    /// for as long as they all run.
    ///
    /// The likely amounts add up. The room each run needs above its likely
    /// amount does not, since runs were found to need theirs independently
    /// of one another. That was measured on commands that ran side by side
    /// on one machine. Runs of the same change, such as one commit's CI
    /// jobs, may miss together, which no record tells.
    ///
    /// Adding runs one by one, in any order, gives the same but for a few
    /// bytes of rounding.
    ///
    /// The CPU is none where that of any run is, so that a total never
    /// leaves a run out.
    pub fn together<'a>(demands: impl IntoIterator<Item = &'a Demand>) -> Self {
        let demands: Vec<&Self> = demands.into_iter().collect();
        let memory: Vec<&Band> = demands.iter().map(|demand| &demand.memory).collect();
        let millicores: Option<Vec<&Band>> = (demands.iter())
            .map(|demand| demand.millicores.as_ref())
            .collect();
        Self {
            memory: Band::together(&memory),
            millicores: millicores.map(|bands| Band::together(&bands)),
        }
    }
}

impl Band {
    fn together(bands: &[&Self]) -> Self {
        let lengths = bands
            .iter()
            .flat_map(|band| [band.likely.len(), band.high.len()]);
        let steps = lengths.max().unwrap_or(0);
        let at = |step: usize| {
            let amounts = (bands.iter()).map(|band| (band.likely.at(step), band.high.at(step)));
            amounts_together(amounts)
        };
        let (likely, high) = (0..steps).map(at).unzip();
        let (likely_after, high_after) = at(steps);
        Self {
            likely: Profile::new(likely, likely_after),
            high: Profile::new(high, high_after),
        }
    }
}

/// The likely and the high amount of runs together, from those of each.
/// Independent misses add up by their squares.
fn amounts_together(amounts: impl Iterator<Item = (u64, u64)>) -> (u64, u64) {
    let (likely, squares) = amounts.fold((0_u64, 0_u128), |(sum, squares), (likely, high)| {
        let room = u128::from(high.saturating_sub(likely));
        (
            sum.saturating_add(likely),
            squares.saturating_add(room * room),
        )
    });
    let room = squares.isqrt();
    let room = room + u128::from(room * room < squares);
    let room = u64::try_from(room).unwrap_or(u64::MAX);
    (likely, likely.saturating_add(room))
}
