use anyhow::Result;
use shoal_refs::CommitId;

use crate::{
    Reviews,
    attestation::{
        of_commit,
        status::{Part, head_review},
    },
    daemon::Daemon,
    forge::ci::commit_status::CommitStatus,
    git,
    model::Workspace,
    required::{series_start, whole_attesting},
    series,
};

impl Reviews {
    /// The `shoal/review` status the reviews of `workspace` give `head`,
    /// whose series they attest as a whole or, under the workspace's
    /// `[review] unit = "commit"`, commit by commit; none when nobody asked
    /// a reviewer to review it.
    pub async fn head_status(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        head: &CommitId,
    ) -> Result<Option<CommitStatus>> {
        let unit = daemon.settings().settings(workspace).await?.review.unit;
        let reviews = self.oldest_first(workspace).await?;
        let base = series_start(daemon, workspace, &reviews, head).await?;
        let commits = (&base, head);
        let whole = whole_attesting(&workspace.path, commits, &reviews).await?;
        let parts = match series::by_commit(&workspace.path, commits, unit).await? {
            Some(series) => (series.iter())
                .map(|commit| Part {
                    reviews: of_commit(commit, &whole, &reviews),
                    commits: 1,
                })
                .collect(),
            None => vec![Part {
                commits: git::status::commits_between(
                    &workspace.path,
                    base.as_str(),
                    head.as_str(),
                )
                .await?,
                reviews: whole,
            }],
        };
        Ok(head_review(&parts).map(|review| review.status()))
    }
}
