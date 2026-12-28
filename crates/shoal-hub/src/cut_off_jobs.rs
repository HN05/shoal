use std::time::Duration;

use anyhow::{Result, anyhow};
use futures_util::future::join_all;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        Member,
        link::{Call, Reply},
        reruns::{CutOffJob, CutOffRerun, RerunJob},
    },
};

use crate::{Hub, daemon::Daemon, log, membership, session::unexpected, time::UnixTime};
use records::{Held, forget, held_jobs, keep};

const RERUN_EVERY: Duration = Duration::from_secs(60);

const PATIENCE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Reran,
    Settled,
    Waiting,
    GivenUp(String),
}

impl Hub {
    pub async fn hand_cut_off_jobs(
        &self,
        daemon: &dyn Daemon,
        jobs: Vec<CutOffJob>,
    ) -> Result<bool> {
        if jobs.is_empty() || self.is_hub(daemon) {
            return Ok(false);
        }
        if membership::load(&self.store.state()).is_none() {
            return Ok(false);
        }
        let call = Call::CutOff {
            jobs,
            sent_at: UnixTime::now(),
        };
        match self.through_hub(call).await? {
            Reply::Delivered => Ok(true),
            reply => Err(unexpected(reply)),
        }
    }

    pub(crate) async fn hear_cut_off(&self, member: &MemberId, jobs: Vec<CutOffJob>) -> Result<()> {
        let member = member.clone();
        (self.store)
            .write(move |tx| {
                keep(tx, &member, &jobs);
                Ok(())
            })
            .await?;
        self.cut_off_jobs.notify_one();
        Ok(())
    }

    pub(crate) async fn keep_rerunning_cut_off_jobs(&self, daemon: &dyn Daemon) {
        let mut every = tokio::time::interval(RERUN_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = every.tick() => {}
                () = self.cut_off_jobs.notified() => {}
            }
            if !self.is_hub(daemon) {
                continue;
            }
            let rerun = self.rerun_cut_off_jobs(daemon, UnixTime::now());
            if let Err(error) = self.slow_record.pass("hub job reruns", rerun).await {
                log!("hub: could not rerun the CI jobs machines cut off: {error:#}");
            }
        }
    }

    async fn rerun_cut_off_jobs(&self, daemon: &dyn Daemon, now: UnixTime) -> Result<()> {
        let held = held_jobs(&self.store.state());
        if held.is_empty() {
            return Ok(());
        }
        let machines = self.rerunning_machines(daemon).await?;
        let mut reran = Vec::new();
        for held in held {
            let rerun = self.rerun_anywhere(daemon, &machines, &held.job).await;
            match outcome(&held.job, rerun, now) {
                Outcome::Waiting => continue,
                Outcome::Reran => reran.push(self.reran(&held).await),
                Outcome::Settled => {}
                Outcome::GivenUp(reason) => self.alert_given_up(&held, &reason).await,
            }
            let job = held.job;
            (self.store)
                .write(move |tx| {
                    forget(tx, &job);
                    Ok(())
                })
                .await?;
        }
        self.notify_reran(daemon, &reran).await;
        Ok(())
    }

    async fn rerunning_machines(&self, daemon: &dyn Daemon) -> Result<Vec<Member>> {
        let members = self.local_hub_overview(daemon).await?.members;
        Ok((members.into_iter())
            .filter(|member| member.connected && !member.hub)
            .collect())
    }

    async fn rerun_anywhere(
        &self,
        daemon: &dyn Daemon,
        machines: &[Member],
        job: &CutOffJob,
    ) -> Result<CutOffRerun> {
        let mut rerun = daemon.cut_off_jobs().rerun_cut_off(job).await;
        for machine in machines {
            if answered(&rerun) {
                break;
            }
            rerun = latest(rerun, self.rerun_on(&machine.id, job).await);
        }
        rerun
    }

    async fn rerun_on(&self, id: &MemberId, job: &CutOffJob) -> Result<CutOffRerun> {
        let calls = (self.link_to(id).await).ok_or_else(|| anyhow!("machine {id} is offline"))?;
        match calls.call(Call::RerunCutOff { job: job.clone() }).await? {
            Reply::CutOffRerun(rerun) => Ok(rerun),
            reply => Err(unexpected(reply)),
        }
    }

    async fn reran(&self, held: &Held) -> RerunJob {
        let machine = self.member_name(&held.member).await;
        let job = &held.job;
        RerunJob {
            run: job.run.clone(),
            name: job.name.clone(),
            source: job.source.clone(),
            cut_off_by: job.cut_off_by.clone(),
            machine,
        }
    }

    async fn notify_reran(&self, daemon: &dyn Daemon, reran: &[RerunJob]) {
        if reran.is_empty() {
            return;
        }
        for job in reran {
            log!("hub: reran {job}");
            self.tell_machines_of_rerun(None, job).await;
            report_here(daemon, job).await;
        }
        let reran: Vec<String> = reran.iter().map(ToString::to_string).collect();
        let message = format!(
            "Reran CI jobs on their forges, where any runner can take them: {}",
            reran.join("; ")
        );
        (self.notify(daemon, About::default(), AlertKind::JobsRerun, message)).await;
    }

    /// Tell the other machines of this one's network that `job`, which this
    /// one cut off, runs again.
    pub async fn tell_rerun(&self, daemon: &dyn Daemon, job: &RerunJob) -> Result<()> {
        if self.is_hub(daemon) {
            self.tell_machines_of_rerun(None, job).await;
            return Ok(());
        }
        if membership::load(&self.store.state()).is_none() {
            return Ok(());
        }
        match self
            .through_hub(Call::JobReran { job: job.clone() })
            .await?
        {
            Reply::Delivered => Ok(()),
            reply => Err(unexpected(reply)),
        }
    }

    pub(crate) async fn hear_rerun(
        &self,
        daemon: &dyn Daemon,
        from: &MemberId,
        job: &RerunJob,
    ) -> Result<()> {
        let here = daemon.cut_off_jobs().report_rerun(job);
        tokio::join!(here, self.tell_machines_of_rerun(Some(from), job)).0
    }

    /// A machine that cannot hear it reads the run's own state once it
    /// connects, as for any run its spaces follow.
    async fn tell_machines_of_rerun(&self, from: Option<&MemberId>, job: &RerunJob) {
        let mut machines = self.links.connected();
        machines.retain(|id| from != Some(id));
        let telling = machines.iter().map(|id| async move {
            if let Err(error) = self.tell_machine_of_rerun(id, job).await {
                log!("hub: machine {id} did not hear that {job} runs again: {error:#}");
            }
        });
        join_all(telling).await;
    }

    async fn tell_machine_of_rerun(&self, id: &MemberId, job: &RerunJob) -> Result<()> {
        let calls = (self.link_to(id).await).ok_or_else(|| anyhow!("machine {id} is offline"))?;
        match calls.call(Call::JobReran { job: job.clone() }).await? {
            Reply::Delivered => Ok(()),
            reply => Err(unexpected(reply)),
        }
    }

    async fn alert_given_up(&self, held: &Held, reason: &str) {
        let machine = self.member_name(&held.member).await;
        let job = &held.job;
        let message = format!(
            "CI job {}, which machine {machine} cut off, was not rerun: {reason}; rerun {} on its forge",
            job.name, job.run
        );
        // News of that machine rather than of the hub's.
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications.notify_user(alert).await;
    }
}

async fn report_here(daemon: &dyn Daemon, job: &RerunJob) {
    if let Err(error) = daemon.cut_off_jobs().report_rerun(job).await {
        log!("hub: the spaces here did not hear that {job} runs again: {error:#}");
    }
}

fn answered(rerun: &Result<CutOffRerun>) -> bool {
    matches!(rerun, Ok(rerun) if *rerun != CutOffRerun::NoLogin)
}

/// An earlier failure wins over a later machine without a login, so a job
/// given up names why.
fn latest(earlier: Result<CutOffRerun>, later: Result<CutOffRerun>) -> Result<CutOffRerun> {
    match (earlier, later) {
        (Err(error), Ok(CutOffRerun::NoLogin)) => Err(error),
        (Err(error), later) => {
            log!("hub: a rerun of a CI job a machine cut off failed: {error:#}");
            later
        }
        (Ok(_), later) => later,
    }
}

fn outcome(job: &CutOffJob, rerun: Result<CutOffRerun>, now: UnixTime) -> Outcome {
    let expired = now.duration_since(job.stopped_at) >= PATIENCE;
    let reason = match rerun {
        Ok(CutOffRerun::Rerun) => return Outcome::Reran,
        Ok(CutOffRerun::Settled) => return Outcome::Settled,
        _ if !expired => {
            if let Err(error) = &rerun {
                log!("hub: rerun of {} of run {}: {error:#}", job.name, job.run);
            }
            return Outcome::Waiting;
        }
        Ok(CutOffRerun::Unfinished) => "its run has not finished".to_owned(),
        Ok(CutOffRerun::NoLogin) => {
            "no connected machine has the user's login for its forge".to_owned()
        }
        Err(error) => format!("{error:#}"),
    };
    Outcome::GivenUp(reason)
}

pub(crate) mod records;
#[cfg(test)]
mod tests;
