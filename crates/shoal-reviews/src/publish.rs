//! Publishing a finished review to its PR, as a comment review of the
//! commit it covers. A finding becomes a line comment only where the PR's
//! changes up to that commit show its last line, since the forge refuses a
//! comment on any other line.
use std::{collections::HashSet, fmt::Write as _};

use anyhow::{Context as _, Result, bail};
use shoal_forge::items::{
    action::{Sent, Unanswered},
    review::{HeadMoved, diff::Diff},
};
use shoal_refs::CommitId;

use crate::{
    Reviews,
    daemon::Daemon,
    forge::items::{
        link::LinkKind,
        reference::ItemRef,
        review::{LineComment, NewReview, ReviewVerdict, ReviewedCommit, Side},
    },
    git, log,
    model::{Space, SpaceLinks},
    reviews::{
        AUTOMATED_NOTE, Author, Publication, Review, ReviewId, ReviewState, ReviewTarget, Severity,
        severity_counts,
    },
    store,
};
use shoal_protocol::{code::CodeAt, threads::Thread};

/// The reviews a publish posts, in order, and the PR it posts them on.
#[derive(Debug)]
struct Publishing<'a> {
    pull: ItemRef,
    reviews: Vec<&'a Review>,
}

impl Reviews {
    /// Publish finished review `id` to its PR with the other reviews of
    /// its series, in order, each as a comment review of its own commit,
    /// and record what each did. With `sync`, each finding placed as a
    /// line comment links to its forge thread. The reviews come back as
    /// published; a failure is recorded, leaves the series' later reviews
    /// for a retry, and refuses the request.
    pub async fn publish(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        sync: bool,
    ) -> Result<Vec<Review>> {
        // Held from the read of what is published to its record, so two
        // requests never both post a review.
        let _publishing = self.publishing.lock().await;
        let review = self.stored(id).await?;
        let series = self.series(&review).await?;
        let space = daemon.spaces().space(&review.workspace_id).await?;
        let publishing = plan(&review, &series, &space.links)?;
        for review in &publishing.reviews {
            let published = (&space, &publishing.pull, sync);
            let publication = self.publish_one(daemon, published, review);
            match publication.await {
                Publication::Published { .. } => {}
                Publication::Failed { error } => {
                    bail!("publishing {} failed: {error}", review.selector())
                }
                Publication::Sending { url } => bail!(
                    "{} may be on {url}: the forge's answer to its post was lost, so Shoal \
                     posts it no more; check the PR",
                    review.selector()
                ),
            }
        }
        let mut published = Vec::new();
        for review in publishing.reviews {
            published.push(self.review(daemon, review.id).await?);
        }
        Ok(published)
    }

    /// Publish review `id`, which just finished and `ends` its request,
    /// with its series, when its request asked for that, as a trigger's
    /// does. A failure is recorded with the review.
    pub(crate) async fn publish_requested(&self, daemon: &dyn Daemon, id: ReviewId, ends: bool) {
        let Ok(review) = self.stored(id).await else {
            return;
        };
        let requested = matches!(review.target, ReviewTarget::Pr { publish: true, .. });
        if !(requested && ends) {
            return;
        }
        if let Err(error) = self.publish(daemon, id, true).await {
            log!("publishing review {id}: {error:#}");
        }
    }

    /// The reviews of the series `review` is one of, in their order; it
    /// alone for a review of a whole change.
    async fn series(&self, review: &Review) -> Result<Vec<Review>> {
        let Some(lead) = review.part.as_ref().map(|part| part.lead) else {
            return Ok(vec![review.clone()]);
        };
        let records = self.records.clone();
        (self.store)
            .read(move |db| store::series_of(db, &*records, lead))
            .await
    }

    /// Post `review` on `pull` as the agents of `space`, the workspace
    /// whose work it reviews, or the chat that workspace became, link its
    /// placed findings to their forge threads when `sync`, and record what
    /// happened. A review the forge received counts as published whatever
    /// failed after it, since posting it again would repeat it.
    async fn publish_one(
        &self,
        daemon: &dyn Daemon,
        (space, pull, sync): (&Space, &ItemRef, bool),
        review: &Review,
    ) -> Publication {
        let url = pull.to_string();
        // Recorded before the post, so a crash or a failed record after it
        // leaves the review unconfirmed rather than posted again.
        let sending = Publication::Sending { url: url.clone() };
        if let Err(error) = self.record_publication(review.id, sending).await {
            return Publication::Failed {
                error: format!("recording the publication failed: {error:#}"),
            };
        }
        let publication = match submit(daemon, space, pull, review).await {
            Ok(placed) => {
                if sync && let Err(error) = self.link_findings(pull, (review, &placed)).await {
                    log!("linking the findings of review {}: {error:#}", review.id);
                }
                Publication::Published { url }
            }
            // The forge may hold it, so it stays unconfirmed.
            Err(error) if error.downcast_ref::<Unanswered>().is_some() => {
                log!("publishing review {}: {error:#}", review.id);
                Publication::Sending { url }
            }
            Err(error) => Publication::Failed {
                error: format!("{error:#}"),
            },
        };
        if let Err(error) = self
            .record_publication(review.id, publication.clone())
            .await
        {
            log!(
                "recording the publication of review {}: {error:#}",
                review.id
            );
        }
        publication
    }

    async fn record_publication(&self, id: ReviewId, publication: Publication) -> Result<()> {
        self.store
            .write(move |tx| {
                store::set_published(tx, id, &publication);
                Ok(())
            })
            .await
    }
}

/// What publishing `named` posts: every finished review of its `series`
/// not yet published, on the PR its target names, else on the one PR its
/// workspace's `links` assign or opened. Refused while a review of the
/// series is pending, and for a cancelled or published review.
fn plan<'a>(named: &Review, series: &'a [Review], links: &SpaceLinks) -> Result<Publishing<'a>> {
    let selector = named.selector();
    if let Some(pending) = (series.iter()).find(|review| review.state == ReviewState::Pending) {
        bail!(
            "{} is still being written; publish {selector} once it is submitted",
            pending.selector()
        );
    }
    if named.state == ReviewState::Cancelled {
        bail!("{selector} was cancelled, so it has nothing to publish");
    }
    if let Some((review, url)) = (series.iter()).find_map(|review| match &review.published {
        Some(Publication::Sending { url }) => Some((review, url)),
        _ => None,
    }) {
        bail!(
            "{} may already be on {url}: Shoal stopped while posting it, or lost the forge's \
             answer, so it posts it no more; check the PR",
            review.selector()
        );
    }
    let reviews: Vec<&Review> = (series.iter())
        .filter(|review| review.state == ReviewState::Finished)
        .filter(|review| (review.published.as_ref()).is_none_or(Publication::allows_posting))
        .collect();
    if reviews.is_empty() {
        let url = match &named.published {
            Some(Publication::Published { url }) => url.as_str(),
            _ => "its PR",
        };
        bail!("{selector} is already published to {url}");
    }
    let pull = match &named.target {
        ReviewTarget::Pr { url, .. } => url.clone(),
        ReviewTarget::Workspace => {
            linked_pull(links).with_context(|| format!("{selector} has no PR to publish to"))?
        }
    };
    Ok(Publishing { pull, reviews })
}

/// The one PR `links` assign or opened.
fn linked_pull(links: &SpaceLinks) -> Result<ItemRef> {
    let mut pulls: Vec<&ItemRef> = (links.prs.iter().chain(&links.opened))
        .map(|item| &item.url)
        .filter(|url| url.kind() == LinkKind::Pr)
        .collect();
    pulls.dedup();
    match pulls.as_slice() {
        [] => bail!("its workspace links no PR; open one with shoal pr open"),
        [pull] => Ok((*pull).clone()),
        several => {
            let listed: Vec<String> = several.iter().map(ToString::to_string).collect();
            bail!(
                "its workspace links several PRs: {}; unlink those it does not review with \
                 shoal unlink",
                listed.join(", ")
            )
        }
    }
}

/// Submit `review` on `pull` as a review of its commit, with the findings
/// the PR's changes up to that commit show as line comments; those
/// findings with their comments. Where the forge places comments only on
/// the PR's head, and the head moved past the commit, every finding goes
/// in the body with a note that it is outdated. A post the forge received
/// counts as made whatever failed after it, since posting it again would
/// repeat it. Any other failure is not retried, since the review may have
/// reached the forge.
async fn submit<'a>(
    daemon: &dyn Daemon,
    space: &Space,
    pull: &ItemRef,
    review: &'a Review,
) -> Result<Vec<(&'a Thread, LineComment)>> {
    let of = reviewed_commit(space, review).await?;
    let committed = committed_findings(space, review, &of.commit).await?;
    let diff = Diff::of_commit(&of.patch, &of.merge_base, &of.target)?;
    let placed: Vec<_> = (placed(review, |path, line| diff.shows(path, line)).into_iter())
        .filter(|(thread, _)| committed.contains(&thread.id))
        .collect();
    let head = of.commit.clone();
    let posted = NewReview {
        of: Some(of),
        ..new_review(review, &placed, None)
    };
    match received(review, daemon.forge().post(&space.id, pull, posted).await) {
        Ok(()) => Ok(placed),
        // Nothing was sent, and the lines no longer match.
        Err(error) if error.downcast_ref::<HeadMoved>().is_some() => {
            let posted = new_review(review, &[], Some(&head));
            received(review, daemon.forge().post(&space.id, pull, posted).await)?;
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

/// The outcome of `posted`, a post of `review`, with a failure after the
/// forge received it logged as a success.
fn received(review: &Review, posted: Result<()>) -> Result<()> {
    match posted {
        Err(error) if error.downcast_ref::<Sent>().is_some() => {
            log!("publishing review {}: {error:#}", review.id);
            Ok(())
        }
        posted => posted,
    }
}

/// The findings of `review` on a line that `shows` accepts, each with its
/// line comment.
fn placed(review: &Review, shows: impl Fn(&str, u64) -> bool) -> Vec<(&Thread, LineComment)> {
    (review.threads.iter())
        .filter_map(|thread| {
            let (path, line) = reviewed(thread, review)?;
            let line = line.filter(|line| shows(path, *line))?;
            let comment = LineComment {
                path: path.to_owned(),
                line,
                side: Side::New,
                body: render(thread, false),
            };
            Some((thread, comment))
        })
        .collect()
}

/// The commit `review` covers, with the PR's changes up to it from where
/// it forks from the base it was compared with: the series' base for a
/// review of one commit of a series.
async fn reviewed_commit(space: &Space, review: &Review) -> Result<ReviewedCommit> {
    let selector = review.selector();
    let commit = (review.head.clone()).with_context(|| format!("{selector} records no commit"))?;
    let target = match &review.part {
        Some(part) => part.base.clone(),
        None => (review.base.clone()).with_context(|| format!("{selector} records no base"))?,
    };
    let repo = space.workdir.path();
    let merge_base = git::diff::merge_base_of(repo, commit.as_str(), target.as_str()).await?;
    let patch = git::diff::patch_between(repo, &merge_base, &commit).await?;
    Ok(ReviewedCommit {
        commit,
        merge_base,
        target,
        patch,
    })
}

/// The findings of `review` whose file is as `commit` holds it, by thread
/// ID: those whose recorded version of the file is the commit's. A finding
/// written on a file with uncommitted changes, or on an editor's unsaved
/// buffer, points at lines the commit may not have, and one that recorded
/// no version, such as of a file too large to keep, may too.
async fn committed_findings(
    space: &Space,
    review: &Review,
    commit: &CommitId,
) -> Result<HashSet<i64>> {
    let mut committed = HashSet::new();
    for thread in &review.threads {
        let Some(code) = thread.about() else {
            continue;
        };
        let at = &code.original;
        let same = match &at.blob {
            None => false,
            Some(blob) => {
                let held = git::changes::blob_in(space.workdir.path(), commit.as_str(), &at.path);
                held.await?.as_ref() == Some(blob)
            }
        };
        if same {
            committed.insert(thread.id);
        }
    }
    Ok(committed)
}

/// The comment review of `review`: the line comments of the `placed`
/// findings, the summary and every other finding in the body, and the
/// automated-review note when there are findings. A review of `outdated`, a
/// commit newer ones were pushed over, says so.
fn new_review(
    review: &Review,
    placed: &[(&Thread, LineComment)],
    outdated: Option<&CommitId>,
) -> NewReview {
    let elsewhere: Vec<&Thread> = (review.threads.iter())
        .filter(|thread| !placed.iter().any(|(found, _)| found.id == thread.id))
        .collect();
    let mut body = match (&review.part, &review.head) {
        (Some(part), Some(commit)) => format!(
            "Commit {} {} ({} of {}): ",
            commit.short(),
            part.subject,
            part.position,
            part.count
        ),
        _ => String::new(),
    };
    body.push_str(review.summary.as_deref().unwrap_or_default().trim());
    if !elsewhere.is_empty() {
        let heading = match placed.is_empty() {
            true => "Findings:",
            false => "Findings outside the diff:",
        };
        let _ = write!(body, "\n\n{heading}");
        for thread in &elsewhere {
            let _ = write!(body, "\n\n{}", render(thread, true));
        }
    }
    let tally = match severity_counts(&review.threads) {
        counts if counts.is_empty() => "no findings".to_owned(),
        counts => counts,
    };
    let reviewer = match &review.author {
        Author::Reviewer { agent, .. } => agent.to_string(),
        author => author.label(),
    };
    let _ = write!(body, "\n\n_Reviewed by {reviewer}: {tally}._");
    if let Some(head) = outdated {
        let _ = write!(
            body,
            "\n\n_Reviewed commit {}; newer commits were pushed since._",
            head.short()
        );
    }
    if !review.threads.is_empty() {
        let _ = write!(body, "\n\n_{AUTOMATED_NOTE}_");
    }
    NewReview {
        verdict: ReviewVerdict::Comment,
        body,
        commit: None,
        of: None,
        comments: placed.iter().map(|(_, comment)| comment.clone()).collect(),
    }
}

/// The file a finding's thread of `review` is about in the reviewed
/// commit, and the last line of its lines there, counted from 1, which a
/// line comment takes; none for a thread that points at another version,
/// such as a comment written before later commits.
fn reviewed<'a>(thread: &'a Thread, review: &Review) -> Option<(&'a str, Option<u64>)> {
    let code = thread.about()?;
    if code.commit.is_none() || code.commit != review.head {
        return None;
    }
    let CodeAt { path, lines, .. } = &code.original;
    Some((
        path,
        lines.map(|lines| u64::from(lines.end.max(lines.start + 1))),
    ))
}

/// A finding's thread as the forge shows it: its severity, title and
/// opening post, with its location when it is not a comment on that line.
pub(crate) fn render(thread: &Thread, located: bool) -> String {
    let label = match thread.finding.and_then(|finding| finding.severity) {
        Some(Severity::Blocker) => "Blocker",
        Some(Severity::ShouldFix) => "Should fix",
        Some(Severity::Nit) | None => "Nit",
    };
    let location = match (located, thread.about()) {
        (true, Some(code)) => format!(" `{}`", code.original),
        _ => String::new(),
    };
    let body = thread
        .posts
        .first()
        .map_or("", |post| post.post.text.as_str());
    format!("**{label}**{location} — {}\n\n{body}", thread.name)
}

#[cfg(test)]
mod tests;
