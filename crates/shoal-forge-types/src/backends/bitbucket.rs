use base64::{Engine, engine::general_purpose::STANDARD as BASE64};

use crate::{
    ForgeRepo, backends::Routes, numbers::RunNumber, repo::locator::ItemRoute,
    transport::backend::SignIn,
};

mod support;

#[derive(Clone, Copy)]
pub struct Bitbucket;

impl SignIn for Bitbucket {
    /// Both API tokens and access tokens take this static username.
    fn git_username(&self) -> &'static str {
        "x-token-auth"
    }

    /// An API token signs in with its account's email.
    fn uses_account_email(&self) -> bool {
        true
    }

    /// An access token is a bearer token; an API token signs in with its email.
    fn authorization(&self, token: &str, email: Option<&str>) -> String {
        match email {
            Some(email) => format!("Basic {}", BASE64.encode(format!("{email}:{token}"))),
            None => format!("Bearer {token}"),
        }
    }
}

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

#[cfg(test)]
mod tests;
