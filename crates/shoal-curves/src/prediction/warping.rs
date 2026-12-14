//! Open-end dynamic time warping of a running run's curve against one
//! earlier run, one step of the running run at a time. Both curves start
//! together; the running one may end anywhere in the earlier one.
use super::Point;

/// The last row of the warping: for each point of the earlier run, the
/// cheapest alignment of the running run's points so far that ends there.
#[derive(Debug, Clone, Default)]
pub(super) struct Warping {
    row: Vec<Cell>,
}

/// An alignment's summed distance and how many pairs of points it holds.
#[derive(Debug, Clone, Copy)]
struct Cell {
    cost: f64,
    length: u32,
}

impl Cell {
    fn after(self, distance: f64) -> Self {
        Self {
            cost: self.cost + distance,
            length: self.length + 1,
        }
    }

    fn mean(self) -> f64 {
        self.cost / f64::from(self.length)
    }
}

impl Warping {
    /// Add the running run's next point, `point`, against the `earlier`
    /// run's points.
    pub(super) fn advance(&mut self, point: &Point, earlier: &[Point]) {
        let mut row: Vec<Cell> = Vec::with_capacity(earlier.len());
        for (at, other) in earlier.iter().enumerate() {
            let distance = point.distance(other);
            let before = at.checked_sub(1);
            let up = self.row.get(at);
            let left = before.and_then(|before| row.get(before));
            let diagonal = before.and_then(|before| self.row.get(before));
            let cheapest = [diagonal, up, left]
                .into_iter()
                .flatten()
                .min_by(|one, other| one.cost.total_cmp(&other.cost));
            row.push(match cheapest {
                Some(cell) => cell.after(distance),
                None => Cell {
                    cost: distance,
                    length: 1,
                },
            });
        }
        self.row = row;
    }

    /// The earlier run's point the running run has reached, with the mean
    /// distance of the alignment that reaches it: the latest point of least
    /// mean distance, so a run in a level stretch reaches as far into it as
    /// it matches. None before the first point.
    pub(super) fn reached(&self) -> Option<(usize, f64)> {
        let mut reached: Option<(usize, f64)> = None;
        for (at, cell) in self.row.iter().enumerate() {
            let mean = cell.mean();
            if reached.is_none_or(|(_, least)| mean <= least) {
                reached = Some((at, mean));
            }
        }
        reached
    }
}
