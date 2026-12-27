//! The host the daemon runs on, whose headroom seeds' spares wait for, and
//! the agent queue that admits seed builds by their memory.
use std::{collections::HashSet, path::Path};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::queue::{
    OneShotAdmission,
    cache_needs::CacheNeeds,
    state::{JobserverKnown, Measured, MeasuredKind, RunProcesses},
};
use shoal_curves::Cpu;
use shoal_daemon_base::run_usage::{
    Asked, RunKey, RunStop, RunUsage, expected_memory, interruptions, record_run, with_lesson,
};
use shoal_ids::{cache_claim_ids::CacheClaimId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::SpaceTask, runs::Tokens, scope_tokens::ScopeToken};
use shoal_repositories::daemon::{Host, Queue, SeedAdmission, SeedJobs, SeedRequest};
use shoal_schedule::exclusive::{Need, WhenBusy};
use shoal_spaces::tasks::TaskSpace;
use tokio::sync::watch;

use crate::daemon::{
    Manager,
    capacity::{self, MemoryState},
    log,
};

impl Host for Manager {
    fn clear_of_overload(&self, paths: &[&Path]) -> bool {
        let overload = &self.config().machine.overload;
        let memory = capacity::read_memory(
            overload,
            &self.host,
            self.work_limit(),
            self.agents.agent_queue().paused_swap(),
            self.agents.memory_judged(overload).as_ref(),
        );
        // Only the state is read, which no reserve changes.
        let reserve = capacity::Reserve::default();
        let sample = capacity::sample(paths, overload, (&memory, reserve), &self.host);
        let disk_floor = if overload.warning.enabled {
            overload.warning.disk_free_bytes()
        } else {
            0
        };
        sample.memory == MemoryState::Healthy
            && (sample.disk).is_none_or(|disk| disk.free >= disk_floor)
    }
}

impl Queue for Manager {
    fn admit_seed_build<'a>(
        &'a self,
        request: SeedRequest<'a>,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>> {
        Box::pin(async move {
            let SeedRequest {
                repository,
                cache,
                jobs,
                after_stop,
                demands,
                exclusive,
            } = request;
            let state = self.store.state();
            let key = RunKey::SeedBuild {
                cache: cache.to_owned(),
            };
            let estimate = expected_memory(&state, repository, &key, None);
            // A build whose jobs no jobserver bounds takes its whole estimate.
            let per_job = match jobs {
                SeedJobs::Granted => (self.agents).per_job(&state, (repository, &key), estimate),
                SeedJobs::Unbounded => None,
            };
            let forecast = (self.agents).forecast(&state, repository, Asked::by_key(&key));
            let interruptions = interruptions(&state, repository, &key);
            // Recorded before the entry, which names it.
            let space = (self.spaces)
                .record_task(repository, SpaceTask::SeedBuild)
                .await?;
            let measured = Measured {
                kind: MeasuredKind::SeedBuild {
                    space: space.id().clone(),
                    cache: cache.to_owned(),
                },
                estimate,
                per_job,
                needs: CacheNeeds::Warming(demands),
                exclusive: (exclusive.into_iter())
                    .map(|cache| Need {
                        cache,
                        when_busy: WhenBusy::Wait,
                    })
                    .collect(),
            };
            let (stop, stopped) = watch::channel(false);
            let admission = self.agents.agent_queue().request_measured(
                repository,
                None,
                measured,
                after_stop,
                move |_: &str| {
                    stop.send_replace(true);
                },
            );
            if let Some(forecast) = forecast {
                admission.forecasts_with(forecast);
            }
            admission.interrupts_at(interruptions);
            let grants = per_job.map(|_| {
                let (grant, grants) = watch::channel(0);
                admission.grants_with(JobserverKnown::Offered, move |tokens| {
                    grant.send_replace(tokens);
                });
                grants
            });
            let admission = QueuedSeedBuild {
                manager: self,
                repository,
                cache,
                admission,
                stopped,
                space,
                grants,
            };
            Ok(Box::new(admission) as Box<dyn SeedAdmission>)
        })
    }

    fn left_warmings(&self, repository: &RepositoryId) -> Vec<String> {
        self.agents.left_warmings(repository)
    }

    fn end_left_warmings(&self, repository: &RepositoryId, cache: &str) {
        self.agents.end_left_warmings(repository, cache);
    }

    fn cache_claims(&self, repository: &RepositoryId) -> HashSet<CacheClaimId> {
        self.agents.cache_claims_in(repository)
    }

    fn seed_waits_changed(&self) {
        self.agents.agent_queue().wake();
    }

    fn asked_at_once(&self, space: &SpaceId) -> bool {
        self.agents.asked_at_once(space)
    }
}

/// A seed build's admission in the daemon's agent queue.
struct QueuedSeedBuild<'a> {
    manager: &'a Manager,
    repository: &'a RepositoryId,
    cache: &'a str,
    admission: OneShotAdmission<'a>,
    stopped: watch::Receiver<bool>,
    /// The build's space, which goes once the build ends, after its entry.
    space: TaskSpace,
    grants: Option<watch::Receiver<u32>>,
}

impl SeedAdmission for QueuedSeedBuild<'_> {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(self.admission.admitted())
    }

    fn stopped(&self) -> watch::Receiver<bool> {
        self.stopped.clone()
    }

    fn using(&self, memory: u64, swapped: u64, cached: u64) {
        self.admission.using(memory, swapped);
        self.admission.caching(cached);
    }

    fn reads(&self, memory: u64, cpu: Option<Cpu>, jobs: Option<u32>) {
        self.admission.reads(memory, cpu, jobs);
    }

    fn runs_in(&self, group: Option<u32>) {
        self.admission.runs_as(group.map(RunProcesses::Group));
    }

    fn scope_token(&self) -> &ScopeToken {
        self.space.scope_token()
    }

    fn cache_claim(&self) -> Option<CacheClaimId> {
        self.admission.claim()
    }

    fn jobserver_grants(&self) -> Option<watch::Receiver<u32>> {
        self.grants.clone()
    }

    fn jobserver_holds(&self, tokens: Tokens) {
        if self.admission.tokens(tokens) {
            self.manager.agents.agent_queue().wake();
        }
    }

    fn ran(&self, run: RunUsage) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.admission.ended_with(&run.curve);
            let kept = self.admission.kept();
            let run = RunUsage {
                estimate: kept.estimate_at(run.curve.most_jobs()),
                pauses: kept.pauses,
                stop: kept.stop.as_ref().map(RunStop::of_command),
                after_stop: kept.after_stop,
                shortfall: kept.shortfall,
                request: None,
                ..run
            };
            let state = self.manager.store.state();
            let repository = self.repository.clone();
            let key = RunKey::SeedBuild {
                cache: self.cache.to_owned(),
            };
            let run = with_lesson(&state, &repository, &key, run);
            let recorded = (self.manager.store)
                .write(move |tx| {
                    record_run(tx, &repository, &key, &run);
                    Ok(())
                })
                .await;
            if let Err(error) = recorded {
                let (cache, repository) = (self.cache, self.repository);
                log!("warming {cache} of {repository} not recorded: {error:#}");
            }
        })
    }
}
