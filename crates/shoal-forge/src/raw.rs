use anyhow::Result;
use serde_json::Value;

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests, encode},
    backend::Backend,
};
use shoal_forge_types::ForgeRepo;
use shoal_forge_types::raw::HttpMethod;
use shoal_forge_types::raw::RawRequest;

#[shoal_forge_derive::extension(pub RawRequests, pub(crate) RawSteps)]
impl ForgeRepo {
    pub async fn raw(&self, account: &Account, raw: &RawRequest) -> Result<Value> {
        let endpoint = self.raw_endpoint(raw)?;
        let endpoint = if raw.method == HttpMethod::Get {
            self.kind().raw_read(endpoint)
        } else {
            endpoint
        };
        let request = Request::new(raw.method, endpoint, raw.body.clone());
        self.send(account, &request).await
    }

    fn raw_endpoint(&self, raw: &RawRequest) -> Result<String> {
        raw.check()?;
        let (owner, repo) = self.path.rsplit_once('/').unwrap_or(("", &self.path));
        Ok(raw
            .path
            .trim_start_matches('/')
            .replace("{owner}", &encode(owner, false))
            .replace("{repo}", &encode(repo, false)))
    }
}

#[cfg(test)]
mod tests;
