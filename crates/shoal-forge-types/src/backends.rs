pub mod bitbucket;
pub mod forgejo;
pub mod github;
pub mod gitlab;

use crate::{ForgeRepo, numbers::RunNumber, repo::locator::ItemRoute};

shoal_states::states!(
    ForgeKind: Variants {
        GitHub => "github",
        /// Forgejo, and Gitea, which serves the same API.
        Forgejo => "forgejo",
        GitLab => "gitlab",
        /// Bitbucket Cloud.
        Bitbucket => "bitbucket",
    }
);

impl ForgeKind {
    pub fn named(host: &str) -> Option<Self> {
        match host {
            "github.com" => Some(Self::GitHub),
            "gitlab.com" => Some(Self::GitLab),
            "bitbucket.org" => Some(Self::Bitbucket),
            _ => None,
        }
    }
}

macro_rules! dispatch {
    ($kind:expr, $backend:ident => $body:expr) => {
        match $kind {
            $crate::backends::ForgeKind::GitHub => {
                let $backend = $crate::backends::github::GitHub;
                $body
            }
            $crate::backends::ForgeKind::Forgejo => {
                let $backend = $crate::backends::forgejo::Forgejo;
                $body
            }
            $crate::backends::ForgeKind::GitLab => {
                let $backend = $crate::backends::gitlab::GitLab;
                $body
            }
            $crate::backends::ForgeKind::Bitbucket => {
                let $backend = $crate::backends::bitbucket::Bitbucket;
                $body
            }
        }
    };
}
pub(crate) use dispatch;

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub trait Routes {
    fn name(&self) -> &'static str;

    fn nests_groups(&self) -> bool;

    fn issue_route(&self) -> ItemRoute;

    fn pull_route(&self) -> ItemRoute;

    fn branch_route(&self) -> &'static str;

    fn links_item(&self, url: &str) -> bool {
        [
            self.issue_route().marker(),
            self.pull_route().marker(),
            self.branch_route(),
        ]
        .iter()
        .any(|route| url.contains(route))
    }

    fn run_route(&self) -> Option<&'static str> {
        Some("/actions/runs/")
    }

    fn locate_run(&self, repo: &ForgeRepo, target: &str) -> Option<RunNumber>;

    fn numbers_pulls_with_issues(&self) -> bool {
        true
    }
}
