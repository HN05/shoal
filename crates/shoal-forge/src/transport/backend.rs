use anyhow::Result;
use serde_json::Value;

use crate::transport::{account::Account, api::Request, resend::Transient, response::Fetched};
use shoal_forge_types::{
    ForgeRepo,
    backends::{ForgeKind, Routes},
    transport::backend::SignIn,
};
use shoal_http::Unreachable;

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait RepositoryEndpoints {
    fn repo_endpoint(&self, repo: &ForgeRepo, path: &str) -> String;
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Backend: RepositoryEndpoints + Routes + SignIn {
    fn login_hint(&self) -> &'static str;

    async fn send(&self, repo: &ForgeRepo, account: &Account, request: &Request)
    -> Result<Fetched>;

    fn reported_failure(&self, _body: &Value) -> Option<String> {
        None
    }

    fn raw_read(&self, endpoint: String) -> String {
        endpoint
    }

    fn page_size(&self) -> (&'static str, usize);

    fn page<'a>(&self, response: &'a Value, size: usize) -> Option<(&'a [Value], bool)>;

    async fn own_login(&self, repo: &ForgeRepo, account: &Account) -> Result<Option<String>>;
}

pub(crate) trait LoginHint<T> {
    fn hint_login(self, backend: &(impl Backend + ?Sized)) -> Result<T>;
}

impl<T> LoginHint<T> for Result<T> {
    fn hint_login(self, backend: &(impl Backend + ?Sized)) -> Result<T> {
        self.map_err(|error| {
            if login_may_fix(&error) {
                error.context(backend.login_hint())
            } else {
                error
            }
        })
    }
}

fn login_may_fix(error: &anyhow::Error) -> bool {
    !error.is::<Transient>() && !error.is::<Unreachable>()
}

#[cfg(test)]
mod tests;
