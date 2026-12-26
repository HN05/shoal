use shoal_curves::Forecast;
use shoal_daemon_base::run_usage::{Asked, forecast};
use shoal_ids::repository_ids::RepositoryId;

use crate::Agents;

impl Agents {
    /// A forecast of the new run `asked`, against its repository's earlier
    /// runs; none where memory protection reads no memory, so nothing
    /// reserves by it.
    pub fn forecast(
        &self,
        state: &shoal_store::State,
        repository: &RepositoryId,
        asked: Asked<'_>,
    ) -> Option<Forecast> {
        let reads_memory = self.config.current().machine.overload.memory.enabled;
        reads_memory.then(|| forecast(state, repository, asked))
    }
}
