use crate::Spaces;
use crate::alerting::Alerting;
use crate::daemon::{Daemon, Records};
use crate::model::EventCause;
use anyhow::{Context, Result, anyhow, ensure};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_daemon_base::claims::{Claim, ClaimKind, ClaimMode, Wanted};
use shoal_daemon_base::signals::Wake;
use shoal_daemon_base::workspace_heads::current_head;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::ThreadChange;
use shoal_protocol::target_checks::CompletionEvent;
use shoal_store::Write;
use shoal_store::watches::{Interest, SpaceDependents};
use std::path::{Path, PathBuf};

use crate::{
    config::Effective,
    follow_ups::{FollowUp, FollowUps, Notice},
    hooks::{Hook, HookKind},
    model::{Completion, HandedBack, Space},
    time::UnixTime,
    {
        item_numbers::ItemNumber, notifications::AlertKind, progress, threads,
        workspace_files::Attacher,
    },
};
use decide::{Recorded, Request};
use shoal_protocol::{assignments::Done, space_names::SpaceSelector, threads::CloseCause};
use shoal_refs::CommitId;

fn check_completion(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &Space,
    event: CompletionEvent,
) -> Result<()> {
    judge_completion(tx, records, space, event)?
}

/// The verdict on `event` for `space`, or the failure to read the state it
/// rests on.
fn judge_completion(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &Space,
    event: CompletionEvent,
) -> Result<Result<()>> {
    let state = tx.state();
    if !(shoal_store::spaces::is_workspace(&state, &space.id)
        || shoal_store::spaces::is_chat(&state, &space.id))
    {
        return Ok(Err(anyhow!("no space {}", space.id)));
    }
    let current = super::snapshot::state(&tx.read(), records, &space.id)?;
    Ok(event.judge(space, &current).require())
}

impl Spaces {
    pub(crate) async fn done_at_head(&self, space: &Space) -> Result<bool> {
        let Some(completion) = self.completion(&space.id).await? else {
            return Ok(false);
        };
        Ok(match space.to_workspace() {
            Some(workspace) => current_head(&workspace).await? == completion.head,
            None => true,
        })
    }

    /// A demo that did not stop fails the request, though the completion
    /// stands.
    pub async fn mark_space_done(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        mut done: Done,
        attacher: &Attacher,
    ) -> Result<Completion> {
        done.check()?;
        // Serialize cleanup choices with the PR and completion sweeps, until
        // the demos' stops and the hook have run.
        let (space, _claim) = self.claim_space_items(selector).await?;
        let head = self
            .completion_head(daemon, &space, done.integrated)
            .await?;
        let files = std::mem::take(&mut done.results);
        let results = (self.keep_results(daemon, &space, files, attacher)).await?;
        self.record_done(daemon, &space, done, head, results).await
    }

    pub async fn undo_space_done(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Completion> {
        let (space, _claim) = self.claim_space_items(selector).await?;
        self.verify_space(daemon, &space).await?;
        let records = self.records.clone();
        let undone = space.clone();
        let (completion, follow_ups) = self
            .store
            .write(move |tx| {
                let id = &undone.id;
                check_completion(tx, records.as_ref(), &undone, CompletionEvent::Undo)?;
                withdraw(tx, records.as_ref(), id)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await?;
        Ok(completion)
    }

    pub async fn completion(&self, id: &SpaceId) -> Result<Option<Completion>> {
        Ok(recorded(&self.store.state(), id))
    }

    pub async fn record_integrated(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        head: CommitId,
    ) -> Result<()> {
        let (id, records) = (id.to_owned(), self.records.clone());
        let follow_ups = self
            .store
            .write(move |tx| {
                let completion = decide::integrated(recorded(&tx.state(), &id), head);
                let (_, follow_ups) = record_completion(tx, &*records, &id, &completion)?;
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    /// Prepare the restore of a stopped agent of the space `id` that a
    /// resume asks for, before it takes the queue gate. Where a completion
    /// is recorded, take the space's item claim, which recording a
    /// completion holds while it waits for that gate. Returns the space,
    /// unless the completion stays because the space's worktree is not
    /// proven its own. The restore's transaction withdraws a completion
    /// recorded after this read, whose mark verified the worktree.
    pub async fn prepare_reopen(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<(Option<Claim>, Option<Space>)> {
        let selector = SpaceSelector::id(id);
        if self.completion(id).await?.is_none() {
            return Ok((None, Some(self.space(&selector).await?)));
        }
        let (space, claim) = self.claim_space_items(&selector).await?;
        if let Err(error) = self.verify_space(daemon, &space).await {
            crate::log!("completion of the resumed agent not withdrawn: {error:#}");
            return Ok((Some(claim), None));
        }
        Ok((Some(claim), Some(space)))
    }

    /// A chat without a repository records an empty HEAD, since its `root_dir`
    /// is no repository.
    async fn completion_head(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        integrated: bool,
    ) -> Result<CommitId> {
        if let Some(workspace) = space.to_workspace() {
            self.verify_worktree(daemon, &workspace).await?;
            return current_head(&workspace).await;
        }
        ensure!(
            !integrated,
            "{space} has no branch of its own whose commits another branch could have"
        );
        if space.workdir.root_dir().is_some() {
            return Ok(String::new().into());
        }
        let (head, _) = (crate::git::head_and_branch(space.workdir.path()).await)
            .context("cannot read the HEAD where the space works")?;
        Ok(head)
    }

    /// The caller holds the space's item claim and has verified ownership and
    /// the completion's HEAD.
    async fn record_done(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        done: Done,
        head: CommitId,
        results: Vec<HandedBack>,
    ) -> Result<Completion> {
        let settings = daemon.settings().space_settings(space).await?;
        let hook = self.done_hook(space, &settings).await?;
        let request = Request {
            keep_demos: done.keep_demos,
            runs_hook: hook.is_some(),
        };
        let cleanup = settings.cleanup.done.enabled;
        let completion = decide::completion(done, head, results, cleanup);
        let alerting = self.alerting(daemon).await;
        let follow_ups = (self.persist_completion(space, &completion, request, alerting)).await?;
        let followed = self.follow_up(daemon, follow_ups).await;
        let hooked = match hook {
            Some((command, _resources)) => {
                (self.run_done_hook(daemon, space, &settings, &command, &completion)).await
            }
            None => Ok(()),
        };
        (followed.and(hooked)).with_context(|| format!("{space} is marked done"))?;
        Ok(completion)
    }

    /// Decides inside the transaction, so a refused repeat leaves nothing.
    /// The transaction runs while no one holds the queue gate, so no
    /// admission starts a restore the completion cancels. `alerting` records
    /// the notice. The demo stops it records name the demos that run now,
    /// and run again after a restart until each has run.
    async fn persist_completion(
        &self,
        space: &Space,
        completion: &Completion,
        request: Request,
        alerting: Alerting,
    ) -> Result<FollowUps> {
        let space = space.clone();
        let completion = completion.clone();
        let now = UnixTime::now();
        let records = self.records.clone();
        let admission = Wanted::sole(ClaimKind::QueueAdmission);
        (self.claims)
            .write_unclaimed(admission, move |tx| {
                check_completion(
                    tx,
                    records.as_ref(),
                    &space,
                    CompletionEvent::Mark {
                        cleanup: completion.cleanup,
                    },
                )?;
                let recorded = apply_completion(tx, records.as_ref(), &space.id, &completion, now);
                let marked = decide::done(&space, &completion, recorded?, request)?;
                let stopping = match marked.stops_demos {
                    true => {
                        let planned = records.demos().plan_stops(tx, &space.id)?;
                        FollowUps::call(FollowUp::StopDemos(planned))
                    }
                    false => FollowUps::default(),
                };
                let finished = records.saved().finish_agents(tx, &space.id)?;
                let notified = alerting.notify(tx, notice_alert(marked.notice))?;
                Ok((stopping.and(marked.follow_ups))
                    .then(FollowUp::Agents(finished))
                    .and(notified))
            })
            .await
    }

    /// Holds off permit and lifecycle changes until it has run.
    async fn done_hook(
        &self,
        space: &Space,
        settings: &Effective,
    ) -> Result<Option<(PathBuf, Claim)>> {
        let Some(command) = Self::space_hook(space, HookKind::PostDone, settings) else {
            return Ok(None);
        };
        let guard = (self.claims).space_resources([&space.id], ClaimMode::Exclusive);
        let guard = guard.await?;
        Ok(Some((command, guard)))
    }

    /// A failure also alerts, and never undoes completion.
    async fn run_done_hook(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        settings: &Effective,
        command: &Path,
        completion: &Completion,
    ) -> Result<()> {
        let hook = Hook::PostDone(completion);
        let ran = (self.run_space_hook(daemon, hook, space, settings, command)).await;
        if let Err(error) = &ran {
            let message = format!("finished; {error:#}");
            let notice = Notice::about(&space.name, &space.id, AlertKind::HookFailed, message);
            self.notify(daemon, notice).await;
        }
        ran
    }
}

pub fn completion_dependents<D: SpaceDependents>() -> Interest {
    Interest::space_dependents::<rows::CompletionKind, D>()
}

pub fn recorded(state: &shoal_store::State, id: &SpaceId) -> Option<Completion> {
    rows::read(state, id)
}

pub fn is_done(state: &shoal_store::State, id: &SpaceId) -> bool {
    rows::done(state, id)
}

pub fn done_interest() -> shoal_store::watches::Interest {
    shoal_store::watches::Interest::in_any_space::<rows::CompletionKind>()
}

pub fn done_spaces(state: &shoal_store::State) -> std::collections::HashSet<SpaceId> {
    rows::done_spaces(state)
}

#[cfg(any(test, feature = "test-support"))]
pub fn record_done(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let completion = Completion {
        head: "0".repeat(40).parse()?,
        cleanup: false,
        integrated: false,
        results: Vec::new(),
        summary: None,
        error: None,
    };
    rows::write(tx, id, &completion, EventCause::Manual)
}

/// Refuses a space a recording of its pooled start run again replaces, which
/// would take the completion with it.
pub fn record_completion(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    completion: &Completion,
) -> Result<(bool, FollowUps)> {
    let state = tx.state();
    super::pooled::ensure_staying(&state, records, id)?;
    let recorded = rows::read(&state, id);
    rows::write(tx, id, completion, EventCause::Manual)?;
    let changed = recorded.as_ref() != Some(completion);
    Ok((changed, completion_changed(id)))
}

pub fn take_completion(tx: &Write<'_>, id: &SpaceId) -> Result<Option<(Completion, FollowUps)>> {
    let taken = rows::forget(tx, id);
    Ok(taken.map(|completion| (completion, completion_changed(id))))
}

/// Cleanup reads a space's completion, and Shoal assigns the agent account on
/// the forge only while the space's work is not done.
fn completion_changed(id: &SpaceId) -> FollowUps {
    FollowUps::wake(Wake::Cleanup).then(FollowUp::SettleAgents(id.clone()))
}

fn apply_completion(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    completion: &Completion,
    now: UnixTime,
) -> Result<Recorded> {
    let (replaced, recorded) = record_completion(tx, records, id, completion)?;
    let (summarized, status) = progress::record_status(tx, id, completion.summary.as_deref(), now)?;
    let (unblocked, unblocking) = progress::remove_blockers(tx, id, now)?;
    let (closed, closing) = threads::close(tx, records.coordination(), id, CloseCause::Completion)?;
    let broadcast =
        crate::opened_elsewhere::record_change(tx, records, id, ThreadChange::Completed)?;
    // Finished work leaves its failed turn alone, and has nothing left for
    // a timer to wake it for.
    records.wakes().cancel_wake(tx, id)?;
    Ok(Recorded {
        replaced,
        progressed: summarized | unblocked,
        closed,
        follow_ups: (FollowUps::call(FollowUp::Coordination(closing)).and(recorded))
            .and(status)
            .and(unblocking)
            .and(broadcast),
    })
}

/// The alert that reports `notice` to the space's coordinator, or else the
/// user.
fn notice_alert(notice: Notice) -> NewAlert {
    NewAlert::shoal(
        notice.kind,
        About::space(&notice.name, &notice.id),
        notice.message,
    )
}

/// Withdraw the completion of `space`, whose stopped agent the resume that
/// `tx` records restores: the restore says its work is not finished, so a
/// protection stop restores the agent and completion cleanup leaves the
/// space. A space without a completion, or whose state refuses the
/// withdrawal, keeps what it has, and its agent resumes all the same.
pub fn reopen_for_resume(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &Space,
) -> Result<FollowUps> {
    if !rows::done(&tx.state(), &space.id) {
        return Ok(FollowUps::default());
    }
    if let Err(error) = judge_completion(tx, records, space, CompletionEvent::Undo)? {
        crate::log!("completion of the resumed agent not withdrawn: {error:#}");
        return Ok(FollowUps::default());
    }
    Ok(withdraw(tx, records, &space.id)?.1)
}

/// Withdraw the completion of the space `id` and reopen the threads it
/// closed.
fn withdraw(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<(Completion, FollowUps)> {
    let taken = take_completion(tx, id)?;
    let reopened = reopen_threads(tx, records, id)?;
    decide::undone(taken, reopened)
}

fn reopen_threads(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<FollowUps> {
    let reopen = threads::reopen(tx, records.coordination(), id, CloseCause::Completion);
    let (_, reopening) = reopen?;
    let broadcast = crate::opened_elsewhere::record_change(tx, records, id, ThreadChange::Undone)?;
    Ok(FollowUps::call(FollowUp::Coordination(reopening)).and(broadcast))
}

pub fn done_notice(space: &str, completion: &Completion, closed: &[ItemNumber]) -> String {
    let mut notice = String::from("finished");
    if completion.integrated {
        notice.push_str("; integrated elsewhere");
    }
    notice.push_str(if completion.cleanup {
        "; cleanup requested"
    } else {
        "; no cleanup requested"
    });
    push_completion_details(&mut notice, space, completion, closed);
    notice
}

fn push_completion_details(
    notice: &mut String,
    space: &str,
    completion: &Completion,
    closed: &[ItemNumber],
) {
    if let [number] = closed {
        notice.push_str(&format!("; closed thread {}", number.thread()));
    } else if !closed.is_empty() {
        let numbers: Vec<_> = (closed.iter())
            .map(|number| number.thread().to_string())
            .collect();
        notice.push_str(&format!("; closed threads {}", numbers.join(", ")));
    }
    if !completion.results.is_empty() {
        notice.push_str(&format!(
            "; results in shoal files {space}: {}",
            results_preview(&completion.results)
        ));
    }
    if let Some(summary) = &completion.summary {
        notice.push_str(&format!("; summary: {summary}"));
    }
}

pub fn results_preview(results: &[HandedBack]) -> String {
    const NAMED: usize = 3;
    let names: Vec<_> = results
        .iter()
        .take(NAMED)
        .map(|result| result.name.as_str())
        .collect();
    match results.len().saturating_sub(NAMED) {
        0 => names.join(", "),
        more => format!("{} and {more} more", names.join(", ")),
    }
}

mod decide;
pub(crate) mod rows;

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
impl Spaces {
    /// Commit `shoal done` of `selector` without a hook, and return its
    /// follow-ups undispatched, as a crash right after the commit leaves
    /// them.
    pub async fn commit_done_for_test(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<FollowUps> {
        let (space, _claim) = self.claim_space_items(selector).await?;
        let head = self.completion_head(daemon, &space, false).await?;
        let completion = decide::completion(Done::default(), head, Vec::new(), false);
        let request = Request {
            keep_demos: false,
            runs_hook: false,
        };
        let alerting = self.alerting(daemon).await;
        (self.persist_completion(&space, &completion, request, alerting)).await
    }
}
