//! Conflicts between the branches of a repository's unfinished workspaces,
//! which tell that work as soon as it collides. See `docs/design/git.md`
//! (Conflicts between spaces).
use crate::scope::Caller;
use shoal_daemon_base::callers::reach::Question;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;
use sha2::{Digest as _, Sha256};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_refs::CommitId;

use crate::{Spaces, daemon::Daemon, git, log, repository::Selector};

mod files;
mod report;
pub(crate) mod reported;
mod sides;

pub use files::ChangedFiles;
use reported::Covered;
use sides::{Listed, Own, Pair};

/// What the check did with a pair of branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// An earlier pass checked the pair at the same heads.
    Unchanged,
    /// One head is in the other's history, so that branch builds on the
    /// other and cannot conflict with it that way.
    Stacked,
    /// The branches' changes cannot collide, so no trial merge ran.
    Disjoint,
    /// The trial merge found nothing to report.
    Clean,
    /// The trial merge found conflicts, which went to this machine's side.
    Reported,
}

/// A pair the check covered: this machine's workspace and the other one,
/// at their heads, and what the check did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub workspace: SpaceId,
    pub other: SpaceId,
    pub heads: (CommitId, CommitId),
    pub outcome: Outcome,
}

/// What merging two heads would do.
#[derive(Debug, Clone)]
enum Merge {
    /// One head is in the other's history.
    Stacked,
    /// The branches' changes cannot collide.
    Disjoint,
    /// What the trial merge found.
    Tried(Found),
}

/// What a trial merge of two heads found.
#[derive(Debug, Clone)]
struct Found {
    files: Vec<String>,
    changed_on_both_sides: Vec<String>,
}

impl Found {
    fn conflicting(&self) -> bool {
        !self.files.is_empty() || !self.changed_on_both_sides.is_empty()
    }
}

/// This pass's merges by the heads they merged.
type Merges = HashMap<(CommitId, CommitId), Merge>;

/// The repository's sensitive patterns, with the digest a pair's record
/// keeps of them: a pair checked with other patterns is checked again.
struct Sensitive {
    patterns: Vec<String>,
    digest: String,
}

impl Sensitive {
    fn of(patterns: &[String]) -> Self {
        let mut hash = Sha256::new();
        for pattern in patterns {
            hash.update(pattern.as_bytes());
            hash.update([0]);
        }
        let digest = hex::encode(hash.finalize());
        Self {
            patterns: patterns.to_vec(),
            digest,
        }
    }
}

/// What a pass reads besides the pairs: the last check of each pair, the
/// workspaces of this machine it checks, and the other machines'
/// unfinished workspaces once a repository that turns the check on needs
/// them, none while the hub cannot be reached.
struct Pass {
    covered: Covered,
    here: HashSet<SpaceId>,
    elsewhere: tokio::sync::OnceCell<Option<Vec<Listed>>>,
}

impl Pass {
    /// Whether the last check of `pair` covered it as it is now: its heads,
    /// the branch it reported under and the `sensitive` patterns.
    fn covers(&self, pair: &Pair<'_>, sensitive: &Sensitive) -> bool {
        (self.covered.get(&pair_ids(pair))).is_some_and(|check| {
            check.heads == pair_heads(pair)
                && check.branch == pair.side.workspace.branch.branch
                && check.sensitive == sensitive.digest
        })
    }

    /// The other machines' unfinished workspaces, as the hub's directory
    /// lists them; none without a hub or while it cannot be reached.
    async fn elsewhere(&self, daemon: &dyn Daemon) -> &[Listed] {
        let listed = self.elsewhere.get_or_init(async || {
            match daemon
                .hub()
                .hub_view(Caller::root(), Question::Control)
                .await
            {
                Ok(view) => Some(sides::listed(view)),
                Err(error) => {
                    log!("conflicts between spaces check this machine's alone: {error:#}");
                    None
                }
            }
        });
        listed.await.as_deref().unwrap_or_default()
    }

    /// Whether the pass keeps the last check of a pair with `other` though
    /// it checked none: `other` runs on another machine, which the hub
    /// could not list this pass.
    fn keeps_unread(&self, other: &SpaceId) -> bool {
        matches!(self.elsewhere.get(), Some(None)) && !self.here.contains(other)
    }
}

impl Spaces {
    /// Check this machine's unfinished workspaces against the other
    /// unfinished branches of their repository, in each repository that
    /// turns the check on, and report each pair that conflicts at new
    /// heads. A repository whose check fails holds back no other, and keeps
    /// what earlier passes recorded of its pairs.
    pub async fn check_conflicts_between_spaces(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<Vec<Checked>> {
        let own = self.unfinished_workspaces().await?;
        let pass = Pass {
            covered: reported::covered(&self.store.state()),
            here: own.iter().map(|own| own.workspace.id.clone()).collect(),
            elsewhere: Default::default(),
        };
        let repositories = by_repository(own);
        let (mut checked, mut untouched, mut failure) = (Vec::new(), HashSet::new(), None);
        for (id, own) in repositories {
            let receivers: Vec<SpaceId> = own.iter().map(|own| own.workspace.id.clone()).collect();
            match self.check_repository(daemon, &id, own, &pass).await {
                Ok(pairs) => checked.extend(pairs),
                Err(error) => {
                    untouched.extend(receivers);
                    failure.get_or_insert(error.context(format!("repository {id}")));
                }
            }
        }
        self.forget_other_pairs(&pass, &checked, &untouched).await?;
        failure.map_or(Ok(checked), Err)
    }

    /// Check `own`, this machine's unfinished workspaces of the repository
    /// `id`, against each other and against the other machines'; nothing
    /// when the repository leaves the check off.
    async fn check_repository(
        &self,
        daemon: &dyn Daemon,
        id: &RepositoryId,
        own: Vec<Own>,
        pass: &Pass,
    ) -> Result<Vec<Checked>> {
        let settings = daemon.settings().repository_settings(id).await?;
        if !settings.conflicts.between_spaces {
            return Ok(Vec::new());
        }
        let repository = daemon.repositories().repository(Selector::from(id)).await?;
        // No worktree's attributes or merge drivers apply in the common
        // directory, so the merges write nothing into a worktree (#2277).
        let git_dir = git::common_dir(&repository.path).await?;
        let elsewhere = pass.elsewhere(daemon).await;
        let bases = sides::Bases::of(&own, elsewhere);
        let sides = sides::with_heads(&repository, &git_dir, own, elsewhere).await?;
        let sensitive = Sensitive::of(&settings.conflicts.sensitive);
        let mut merges = Merges::new();
        let mut checked = Vec::new();
        for pair in sides::pairs(&sides, &bases) {
            let outcome = match pass.covers(&pair, &sensitive) {
                true => Outcome::Unchanged,
                false => {
                    let merge = (self.merge(&git_dir, &pair, &sensitive, &mut merges)).await?;
                    self.settle_pair(daemon, &pair, &sensitive, merge).await?
                }
            };
            let (workspace, other) = pair_ids(&pair);
            checked.push(Checked {
                workspace,
                other,
                heads: pair_heads(&pair),
                outcome,
            });
        }
        Ok(checked)
    }

    /// What merging the pair's heads would do, merged once per pass for a
    /// pair of this machine's workspaces, which each side asks for.
    async fn merge(
        &self,
        git_dir: &Path,
        pair: &Pair<'_>,
        sensitive: &Sensitive,
        merges: &mut Merges,
    ) -> Result<Merge> {
        let key = sides::merge_key(pair);
        if let Some(merge) = merges.get(&key) {
            return Ok(merge.clone());
        }
        let merge = self.trial_merge(git_dir, pair, sensitive).await?;
        merges.insert(key, merge.clone());
        Ok(merge)
    }

    /// Record that `pair` was checked at its heads with `sensitive`, after
    /// reporting a conflict `merge` found to the pair's side here.
    async fn settle_pair(
        &self,
        daemon: &dyn Daemon,
        pair: &Pair<'_>,
        sensitive: &Sensitive,
        merge: Merge,
    ) -> Result<Outcome> {
        let outcome = match merge {
            Merge::Stacked => Outcome::Stacked,
            Merge::Disjoint => Outcome::Disjoint,
            Merge::Tried(found) if found.conflicting() => {
                // Reported before it is recorded: a failure in between
                // repeats the report rather than losing it.
                self.report_conflict(daemon, pair, &found).await?;
                Outcome::Reported
            }
            Merge::Tried(_) => Outcome::Clean,
        };
        self.record_pair(pair, sensitive).await?;
        Ok(outcome)
    }

    /// What merging the pair's heads would do: nothing for heads where one
    /// builds on the other or whose changes cannot collide, else what a
    /// merge leaves conflicted and the `sensitive` files both changed.
    async fn trial_merge(
        &self,
        path: &Path,
        pair: &Pair<'_>,
        sensitive: &Sensitive,
    ) -> Result<Merge> {
        if sides::built_on_each_other(path, pair).await? {
            return Ok(Merge::Stacked);
        }
        if !self.changed_files.may_conflict(path, pair).await? {
            return Ok(Merge::Disjoint);
        }
        let (head, other) = (pair.side.head.as_str(), pair.other.head.as_str());
        let files = git::conflicts::merge_conflicts(path, head, other).await?;
        let changed_on_both_sides =
            git::conflicts::changed_on_both_sides(path, head, other, &sensitive.patterns).await?;
        Ok(Merge::Tried(Found {
            files,
            changed_on_both_sides,
        }))
    }

    async fn record_pair(&self, pair: &Pair<'_>, sensitive: &Sensitive) -> Result<()> {
        let check = reported::Check {
            heads: pair_heads(pair),
            branch: pair.side.workspace.branch.branch.clone(),
            sensitive: sensitive.digest.clone(),
        };
        let (id, other) = pair_ids(pair);
        self.store
            .write(move |db| reported::save(db, &id, &other, &check))
            .await
    }

    /// Forget the pairs the last passes recorded that `checked` leaves out,
    /// of done, removed or merged work or of a repository that turned the
    /// check off, except those of the workspaces `untouched`, whose check
    /// failed, and those with another machine's workspace while the hub
    /// could not be read. The changed files of heads no pair covers go too.
    async fn forget_other_pairs(
        &self,
        pass: &Pass,
        checked: &[Checked],
        untouched: &HashSet<SpaceId>,
    ) -> Result<()> {
        let kept: HashSet<(&SpaceId, &SpaceId)> = (checked.iter())
            .map(|checked| (&checked.workspace, &checked.other))
            .collect();
        let stale: Vec<(SpaceId, SpaceId)> = (pass.covered.keys())
            .filter(|(id, other)| {
                !untouched.contains(id) && !kept.contains(&(id, other)) && !pass.keeps_unread(other)
            })
            .cloned()
            .collect();
        if !stale.is_empty() {
            self.store
                .write(move |db| {
                    reported::forget(db, &stale);
                    Ok(())
                })
                .await?;
        }
        let heads = (checked.iter())
            .flat_map(|checked| [checked.heads.0.clone(), checked.heads.1.clone()])
            .collect();
        self.changed_files.keep_only(&heads);
        Ok(())
    }
}

/// `own` by repository.
fn by_repository(own: Vec<Own>) -> HashMap<RepositoryId, Vec<Own>> {
    let mut repositories: HashMap<_, Vec<Own>> = HashMap::new();
    for own in own {
        (repositories.entry(own.repository.clone()))
            .or_default()
            .push(own);
    }
    repositories
}

/// The heads of this machine's workspace of `pair` and of the other one.
fn pair_heads(pair: &Pair<'_>) -> (CommitId, CommitId) {
    (pair.side.head.clone(), pair.other.head.clone())
}

/// This machine's workspace of `pair` and the other one.
fn pair_ids(pair: &Pair<'_>) -> (SpaceId, SpaceId) {
    let (side, other) = (&pair.side.workspace, &pair.other.workspace);
    (side.id.clone(), other.id.clone())
}

#[cfg(test)]
mod tests;
