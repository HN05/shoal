use shoal_curves::Forecast;
use shoal_daemon_base::run_usage::{RunKey, earlier_curves, predictions_miss_by};
use shoal_ids::repository_ids::RepositoryId;

use crate::Agents;

impl Agents {
    /// A forecast of a new run of `key`, against the curves of its earlier
    /// runs and by what their predictions missed; none where the key has too few, or where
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
            predictions_miss_by(state, repository, key),
        )
    }
}
