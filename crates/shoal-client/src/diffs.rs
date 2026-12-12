use anyhow::Result;
use shoal_protocol::{
    diffs::{DiffDisplay, DiffOutput},
    model::{ConflictCheck, DiffBase},
    protocol::{Body, DiffMethod, Operation, RepoTarget, Responses},
    space_names::SpaceSelector,
};
use tokio::io::BufReader;

use crate::connection::Stream;

use crate::{
    connection::{Daemon, Prepared, Sendable, open_buffered},
    forge::items::reference::ItemInput,
};

pub fn diff_base(workspace: SpaceSelector) -> Prepared<DiffBase> {
    Prepared::new(DiffMethod::DiffBase { workspace })
}

/// The files where `workspace`'s committed HEAD conflicts with `target`, by
/// default its base.
pub fn conflicts(workspace: SpaceSelector, target: Option<String>) -> Prepared<ConflictCheck> {
    Prepared::new(DiffMethod::Conflicts { workspace, target })
}

pub struct Diff {
    responses: Responses<BufReader<Stream>>,
    first: Option<Body>,
}

/// It counts as no use of the workspace. Fails at once when the daemon
/// refuses, as for a workspace on a machine that is offline.
pub async fn diff(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    display: DiffDisplay,
) -> Result<Diff> {
    Diff::open(daemon, DiffMethod::Diff { workspace, display }).await
}

/// The read of a PR's diff, which a picker judges its spaces by before
/// [`PullDiff::open`] sends it.
pub struct PullDiff {
    method: DiffMethod,
}

pub fn pull_diff(target: RepoTarget, item: Option<ItemInput>) -> PullDiff {
    PullDiff {
        method: DiffMethod::PullDiff { target, item },
    }
}

impl PullDiff {
    pub async fn open(self, daemon: &impl Daemon) -> Result<Diff> {
        Diff::open(daemon, self.method).await
    }
}

impl Sendable for PullDiff {
    fn into_operation(self) -> Operation {
        self.method.into()
    }
}

impl Diff {
    async fn open(daemon: &impl Daemon, method: DiffMethod) -> Result<Self> {
        let (stream, first) = open_buffered(daemon, method).await?;
        let first = Some(first.into_result()?);
        Ok(Self {
            responses: Responses::new(stream),
            first,
        })
    }

    /// The next frame, waiting for Git to write; the last is
    /// [`DiffOutput::Exited`].
    pub async fn next(&mut self) -> Result<DiffOutput> {
        let body = match self.first.take() {
            Some(body) => body,
            None => self.responses.next().await?.body.into_result()?,
        };
        match body {
            Body::Diff(output) => Ok(output),
            body => Err(body.unexpected("Diff")),
        }
    }
}
