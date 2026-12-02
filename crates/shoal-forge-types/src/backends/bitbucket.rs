use crate::{ForgeRepo, backends::Routes, numbers::RunNumber, repo::locator::ItemRoute};

#[derive(Clone, Copy)]
pub struct Bitbucket;

impl Routes for Bitbucket {
    fn name(&self) -> &'static str {
        "Bitbucket Cloud"
    }

    fn nests_groups(&self) -> bool {
        false
    }

    fn issue_route(&self) -> ItemRoute {
        ItemRoute::Issue
    }

    fn pull_route(&self) -> ItemRoute {
        ItemRoute::PullRequests
    }

    fn branch_route(&self) -> &'static str {
        "/branch/"
    }

    fn run_route(&self) -> Option<&'static str> {
        None
    }

    fn locate_run(&self, _repo: &ForgeRepo, _target: &str) -> Option<RunNumber> {
        None
    }

    /// Pull requests and issues each count from 1.
    fn numbers_pulls_with_issues(&self) -> bool {
        false
    }
}
