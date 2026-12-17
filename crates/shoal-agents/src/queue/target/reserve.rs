/// The margins a target set's budget reserves, pooled as
/// [`crate::capacity::pooled_margin`] pools them, against `pool`: the
/// running builds' pooled margins, which the budget's free memory left out
/// already. It holds the margins of the running builds that give no memory
/// back, of the givers that keep theirs, and of the claims, by the sum of
/// their squares. What the pool holds beyond them is the budget's to give,
/// and what they need past the pool it owes.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Reserve {
    pool: u64,
    squares: u128,
}

impl Reserve {
    /// The reserve of running builds whose margins pool into `pool`,
    /// without the givers' `margins`, which keep none until placed.
    pub(super) fn without(pool: u64, margins: impl IntoIterator<Item = u64>) -> Self {
        Self {
            pool,
            squares: square(pool).saturating_sub(squares(margins)),
        }
    }

    /// What the pool holds beyond what the reserve needs now.
    pub(super) fn spare(self) -> i128 {
        Self::spare_beside(self.pool, self.squares)
    }

    /// What reserving `margins` too would take of the spare.
    pub(super) fn cost_of(self, margins: impl IntoIterator<Item = u64>) -> i128 {
        let with = self.squares.saturating_add(squares(margins));
        self.spare() - Self::spare_beside(self.pool, with)
    }

    /// Reserve `margins`, returning what that takes of the spare.
    pub(super) fn add(&mut self, margins: impl IntoIterator<Item = u64>) -> i128 {
        let before = self.spare();
        self.squares = self.squares.saturating_add(squares(margins));
        before - self.spare()
    }

    /// Reserve `margins` no more, returning what that gives the spare.
    pub(super) fn remove(&mut self, margins: impl IntoIterator<Item = u64>) -> i128 {
        let before = self.spare();
        self.squares = self.squares.saturating_sub(squares(margins));
        self.spare() - before
    }

    fn spare_beside(pool: u64, squares: u128) -> i128 {
        let needed = i128::try_from(squares.isqrt()).unwrap_or(i128::MAX);
        i128::from(pool) - needed
    }
}

fn squares(margins: impl IntoIterator<Item = u64>) -> u128 {
    (margins.into_iter()).fold(0, |sum, margin| sum.saturating_add(square(margin)))
}

fn square(bytes: u64) -> u128 {
    u128::from(bytes) * u128::from(bytes)
}
