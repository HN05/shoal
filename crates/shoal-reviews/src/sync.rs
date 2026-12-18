//! Keeping published findings and their forge threads in sync: a forge
//! comment lands in its finding, a post in a finding reaches the forge,
//! and a resolve on either side reaches the other, as
//! `docs/design/reviews.md` describes it.
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::{Post, Thread};

use crate::{
    Reviews,
    daemon::{Daemon, ForgeThreads},
    forge::{
        activity::view::{Review as ForgeReview, ReviewComment},
        items::{
            action::{ThreadChange, ThreadTarget, same_user},
            reference::ItemRef,
            review::LineComment,
        },
        numbers::CommentId,
    },
    log,
    reviews::Review,
};

mod decide;
mod delivered;
pub(crate) mod records;

pub(crate) use decide::imported_text;
use decide::{Settle, Steps, decide};
use records::{ForgeThread, LinkWriter, StoredLink};

/// How often a pass reads the forge threads of a PR whose findings hold
/// nothing new, for what people wrote there.
const FORGE_READS: Duration = Duration::from_secs(120);

impl Reviews {
    /// Link each finding of `review` that publishing placed as a line
    /// comment on `pull` to the forge thread that comment started, which a
    /// sync pass then finds by the comment's place and text.
    pub(crate) async fn link_findings(
        &self,
        pull: &ItemRef,
        (review, placed): (&Review, &[(&Thread, LineComment)]),
    ) -> Result<()> {
        let links: Vec<StoredLink> = (placed.iter())
            .map(|(finding, line)| StoredLink {
                thread: finding.id,
                review: review.id,
                workspace_id: review.workspace_id.clone(),
                pull: pull.clone(),
                forge: ForgeThread::Pending {
                    path: line.path.clone(),
                    line: line.line,
                    body: line.body.clone(),
                },
                carried: finding.posts.iter().map(|post| post.number).collect(),
                imported: Vec::new(),
                resolved: false,
            })
            .collect();
        if links.is_empty() {
            return Ok(());
        }
        self.store
            .write(move |tx| {
                for link in links {
                    tx.put(&LinkWriter::new(), link);
                }
                Ok(())
            })
            .await
    }

    /// Carry what is new on each side between the published findings of
    /// `pull`, which the workspace `owner` owns, and their forge threads,
    /// and import the reviews people wrote there since, when [`read_due`]
    /// says to read the forge. One pass runs at a time, so two polls of the
    /// PR never carry a step twice.
    pub async fn sync_pull(
        &self,
        daemon: &dyn Daemon,
        owner: &SpaceId,
        pull: &ItemRef,
    ) -> Result<()> {
        let _syncing = self.syncing.lock().await;
        let links = records::of_pull(&self.store.state(), pull);
        let findings = self.findings(&links).await?;
        if !self.forge_read_due(pull, &links, &findings) {
            return Ok(());
        }
        let space = daemon.spaces().space(owner).await?;
        let read = daemon.forge().review_threads(&space, pull).await?;
        self.record_forge_agent(pull, &read.agent);
        for link in self.found(links, &read).await? {
            let (Some(first), Some(finding)) = (
                link.forge.comment(),
                findings.iter().find(|finding| finding.id == link.thread),
            ) else {
                continue;
            };
            let comments = thread_comments(&read.reviews, first);
            let steps = decide(
                (&link, first),
                finding,
                &comments,
                (&read.agent, read.resolves),
            );
            let carried = self.carry(daemon, &space.id, (&link, first), finding, steps);
            if let Err(error) = carried.await {
                log!("syncing finding {} with {pull}: {error:#}", link.thread);
            }
        }
        self.import_reviews(daemon, &space, pull, &read).await
    }

    /// The findings `links` link.
    async fn findings(&self, links: &[StoredLink]) -> Result<Vec<Thread>> {
        let ids: Vec<i64> = links.iter().map(|link| link.thread).collect();
        let records = self.records.clone();
        (self.store)
            .read(move |db| records.threads().threads(db, &ids))
            .await
    }

    /// `links` with the forge threads `read` shows for those still
    /// pending, each found by its line comment among the agent account's,
    /// which records the found ones.
    async fn found(&self, links: Vec<StoredLink>, read: &ForgeThreads) -> Result<Vec<StoredLink>> {
        let started: Vec<&ReviewComment> = (read.reviews.iter())
            .flat_map(|forge| &forge.comments)
            .filter(|comment| comment.id == comment.thread)
            .filter(|comment| same_user(&comment.author, &read.agent))
            .collect();
        let mut found = Vec::new();
        let links = (links.into_iter())
            .map(|mut link| {
                let posted = (started.iter())
                    .filter(|comment| posted_as(comment, &link.forge))
                    .max_by_key(|comment| comment.id);
                if let (None, Some(comment)) = (link.forge.comment(), posted) {
                    link.forge = ForgeThread::Found {
                        comment: comment.id,
                    };
                    found.push(link.clone());
                }
                link
            })
            .collect();
        if !found.is_empty() {
            self.store
                .write(move |tx| {
                    for link in found {
                        tx.put(&LinkWriter::new(), link);
                    }
                    Ok(())
                })
                .await?;
        }
        Ok(links)
    }

    /// Whether a pass reads `pull`'s forge threads now, as [`read_due`]
    /// decides from the news `links` and `findings` hold. A read is
    /// recorded with the news it reads for.
    fn forge_read_due(&self, pull: &ItemRef, links: &[StoredLink], findings: &[Thread]) -> bool {
        let news = news(links, findings);
        let mut reads = (self.forge_reads.lock()).unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        let due = read_due(&news, reads.get(&pull.to_string()), now);
        if due {
            reads.insert(pull.to_string(), ForgeRead { at: now, news });
        }
        due
    }

    /// Make `steps` for `link` of `finding`, whose forge thread starts with
    /// the comment `first`, as the agents of the space `space`: a reopen
    /// first, so the finding takes posts, then each post, then the
    /// resolution. The link records each post before it is made, so a
    /// crash leaves one undone rather than made twice, and takes the
    /// record back when the post fails, so the next pass makes it. It
    /// records a resolution once made, since a pass that finds it made
    /// only records it.
    async fn carry(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        (link, first): (&StoredLink, CommentId),
        finding: &Thread,
        steps: Steps,
    ) -> Result<()> {
        if steps == Steps::default() {
            return Ok(());
        }
        let (mut link, mut finding) = (link.clone(), finding.clone());
        let pull = link.pull.clone();
        if steps.settle == Some(Settle::Reopen) {
            daemon.threads().reopen(&finding).await?;
            link.resolved = false;
            self.record_link(link.clone()).await?;
        }
        for import in steps.imports {
            link.imported.push(import.comment);
            self.record_link(link.clone()).await?;
            match daemon.threads().post_for_user(&finding, import.text).await {
                Ok(posted) => {
                    link.carried
                        .extend(posted.posts.last().map(|post| post.number));
                    finding = posted;
                    self.record_link(link.clone()).await?;
                }
                Err(error) => {
                    link.imported.retain(|comment| *comment != import.comment);
                    self.record_link(link).await?;
                    return Err(error);
                }
            }
        }
        for (number, text) in steps.replies {
            link.carried.push(number);
            self.record_link(link.clone()).await?;
            let change = ThreadChange {
                thread: ThreadTarget::Comment(first),
                reply: Some(text),
                resolve: None,
            };
            if let Err(error) = daemon.forge().change_thread(space, &pull, change).await {
                link.carried.retain(|carried| *carried != number);
                self.record_link(link).await?;
                return Err(error);
            }
        }
        let resolved = match steps.settle {
            Some(Settle::Dismiss { by }) => {
                daemon.threads().dismiss(&finding, by).await?;
                true
            }
            Some(Settle::Resolve(resolved)) => {
                let change = ThreadChange {
                    thread: ThreadTarget::Comment(first),
                    reply: None,
                    resolve: Some(resolved),
                };
                daemon.forge().change_thread(space, &pull, change).await?;
                resolved
            }
            Some(Settle::Record(resolved)) => resolved,
            Some(Settle::Reopen) | None => return Ok(()),
        };
        link.resolved = resolved;
        self.record_link(link).await
    }

    async fn record_link(&self, link: StoredLink) -> Result<()> {
        self.store
            .write(move |tx| {
                tx.put(&LinkWriter::new(), link);
                Ok(())
            })
            .await
    }
}

/// What a pass carries to the forge, by finding: a link that awaits its
/// thread, as `None`, and each post the forge lacks.
pub(crate) type News = BTreeSet<(i64, Option<u32>)>;

/// A read of a PR's forge threads: when, and the news it read them for.
#[derive(Debug)]
pub(crate) struct ForgeRead {
    at: Instant,
    news: News,
}

/// The news of `links` for `findings`.
fn news(links: &[StoredLink], findings: &[Thread]) -> News {
    let mut news = News::new();
    for link in links {
        if link.forge.comment().is_none() {
            news.insert((link.thread, None));
        }
        let finding = findings.iter().find(|finding| finding.id == link.thread);
        for post in finding
            .map(|finding| uncarried(link, finding))
            .unwrap_or_default()
        {
            news.insert((link.thread, Some(post.number)));
        }
    }
    news
}

/// Whether to read a PR's forge threads at `now`, with `news` to carry,
/// after the `last` read: at once for news that read did not already try
/// to carry, else once [`FORGE_READS`] passed, so a link the forge never
/// shows or a post it keeps refusing costs a read only that often.
fn read_due(news: &News, last: Option<&ForgeRead>, now: Instant) -> bool {
    let Some(last) = last else {
        return true;
    };
    let fresh = !news.is_empty() && !news.is_subset(&last.news);
    fresh || now.duration_since(last.at) >= FORGE_READS
}

/// The comments of the forge thread whose first comment is `first`, from
/// every review that holds one.
fn thread_comments(reviews: &[ForgeReview], first: CommentId) -> Vec<&ReviewComment> {
    (reviews.iter())
        .flat_map(|review| &review.comments)
        .filter(|comment| comment.thread == first)
        .collect()
}

/// The posts of `finding` that its forge thread, which `link` links, lacks.
pub(crate) fn uncarried<'a>(link: &StoredLink, finding: &'a Thread) -> Vec<&'a Post> {
    (finding.posts.iter())
        .filter(|post| post.speaks() && !link.carried.contains(&post.number))
        .collect()
}

/// Whether the forge `comment` is the line comment a pending `thread`
/// awaits, as posted.
fn posted_as(comment: &ReviewComment, thread: &ForgeThread) -> bool {
    let ForgeThread::Pending { path, line, body } = thread else {
        return false;
    };
    comment.path == *path && comment.line == Some(*line) && comment.body.trim() == body.trim()
}

#[cfg(test)]
mod tests;
