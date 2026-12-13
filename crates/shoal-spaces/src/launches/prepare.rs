use super::shape::Shape;
use crate::{Spaces, daemon::Daemon, scope::Caller};
use anyhow::Result;
use shoal_core::launches;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::Launch;

pub(super) enum Preparation {
    Check,
    Launch,
}

pub(super) enum Prepared {
    Open(Option<RepositoryId>),
    Shaped(Shape),
}

impl Spaces {
    pub(super) async fn prepare_start(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        preparation: Preparation,
        caller: &Caller,
    ) -> Result<Prepared> {
        if let Preparation::Launch = preparation {
            self.take_carried(daemon, launch).await?;
        }
        self.select_launch_spaces(daemon, launch).await?;
        if let Preparation::Launch = preparation {
            self.take_parent_repository(daemon, launch, caller).await?;
        }
        self.settle_launch_run(daemon, launch, caller).await?;
        let shape = match preparation {
            Preparation::Check => {
                let repository = self.check_start_permissions(daemon, launch, caller).await?;
                if !launches::decides_space(launch) {
                    return Ok(Prepared::Open(repository));
                }
                let Some(shape) = self.checked_shape(daemon, launch, caller).await? else {
                    return Ok(Prepared::Open(repository));
                };
                shape
            }
            Preparation::Launch => self.launch_shape(daemon, launch, caller).await?,
        };
        launches::ensure_fits(launch, (shape.worktree, shape.branch), Some(&shape.mode))?;
        Ok(Prepared::Shaped(shape))
    }
}
