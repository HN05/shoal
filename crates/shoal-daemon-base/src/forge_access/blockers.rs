use std::collections::HashSet;

use shoal_forge::clearance::{Clearance, NewestRuns, clearance};

use super::ForgeAccess;
use crate::{
    blockers::{Lookup, Lookups, Target},
    forge::items::{link::LinkKind, reference::ItemRef},
    state::BlockerKind,
};

impl ForgeAccess {
    pub async fn look_up_blockers(&self, targets: HashSet<Target>) -> Lookups {
        let account = self.user_account();
        let hosts = self.hosts();
        let mut newest = NewestRuns::default();
        let mut lookups = Lookups::new();
        for (kind, target) in targets {
            let link = match kind {
                BlockerKind::Issue => LinkKind::Issue,
                BlockerKind::Pr => LinkKind::Pr,
                BlockerKind::CiRun => LinkKind::Ci,
                BlockerKind::Space | BlockerKind::Launch | BlockerKind::Setup => continue,
            };
            let cleared = async {
                let item = ItemRef::parse_kind(link, &target)?;
                clearance(&item, &hosts, &account, &mut newest).await
            };
            let lookup = match cleared.await {
                Ok(Clearance::Cleared(how)) => Lookup::Cleared(how),
                Ok(Clearance::Open) => Lookup::Open,
                Err(error) => Lookup::Failed(format!("{error:#}")),
            };
            lookups.insert((kind, target), lookup);
        }
        lookups
    }
}
