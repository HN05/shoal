use shoal_curves::Forecast;
use shoal_daemon_base::run_usage::{RunKey, earlier_curves, earlier_shortfalls};
use shoal_ids::repository_ids::RepositoryId;

use crate::Agents;

impl Agents {
    /// A forecast of a new run of `key`, against the curves and shortfalls
    /// of its earlier runs; none where the key has too few, or where
    /// memory protection reads no memory, so nothing reserves by it.
    pub fn forecast(
        &self,
        state: &shoal_store::State,
        (repository, key): (&RepositoryId, &RunKey),
    ) -> Option<Forecast> {
        if !self.config.current().machine.overload.memory.enabled {
            return None;
        }
        Forecast::new(
            &earlier_curves(state, repository, key),
            earlier_shortfalls(state, repository, key),
        )
    }
}
