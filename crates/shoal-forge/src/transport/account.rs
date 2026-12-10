use anyhow::{Result, bail};

use crate::transport::{http::Signature, memory::Memory};
use shoal_forge_types::{
    ForgeRepo,
    transport::account::{GitLogin, Logins, Missing, Signer},
};

pub struct Account {
    http: shoal_http::Client,
    logins: Logins,
    fallback: Logins,
    memory: Memory,
    missing: Option<Missing>,
}

impl Account {
    pub fn user(logins: Logins, http: shoal_http::Client) -> Self {
        Self {
            http,
            logins,
            fallback: Logins::default(),
            memory: Memory::default(),
            missing: None,
        }
    }

    /// An agent reads from hosts it has no token for with the user's token, as
    /// the agent itself would, but changes nothing there.
    pub fn agent(agent: Logins, user: Logins, http: shoal_http::Client) -> Self {
        Self {
            fallback: user,
            ..Self::user(agent, http)
        }
    }

    /// Every account given `memory` must act as the same account.
    pub fn remembering(self, memory: Memory) -> Self {
        Self { memory, ..self }
    }

    pub fn naming_missing(self, missing: Missing) -> Self {
        Self {
            missing: Some(missing),
            ..self
        }
    }

    pub(crate) fn memory(&self) -> &Memory {
        &self.memory
    }

    pub(crate) fn http(&self) -> &shoal_http::Client {
        &self.http
    }

    pub(crate) async fn authorization(&self, repo: &ForgeRepo) -> Result<Option<Signature>> {
        let Some(signer) = self.signer(&repo.host) else {
            return Ok(None);
        };
        let value = signer.authorization(repo.kind()).await?;
        Ok(Some(vec![("authorization", value)]))
    }

    /// An agent's changes never go out with the user's login it reads with.
    pub(crate) fn require_login(&self, repo: &ForgeRepo) -> Result<()> {
        self.own_signer(repo).map(drop)
    }

    pub async fn git_login(&self, repo: &ForgeRepo) -> Result<GitLogin> {
        self.own_signer(repo)?.git_login(repo.kind()).await
    }

    pub(crate) fn refused(&self, host: &str) {
        if let Some(signer) = self.signer(host) {
            signer.refused();
        }
    }

    pub fn has_login(&self, repo: &ForgeRepo) -> bool {
        self.logins.get(&repo.host).is_some()
    }

    pub fn polled_hosts(&self, now: shoal_time::UnixTime) -> Vec<String> {
        (self.logins.hosts())
            .filter(|host| self.memory.reads_for_others(host, now))
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn reads_anonymously(&self, repo: &ForgeRepo) -> bool {
        self.signer(&repo.host).is_none()
    }

    fn own_signer(&self, repo: &ForgeRepo) -> Result<&Signer> {
        if let Some(signer) = self.logins.get(&repo.host) {
            return Ok(signer);
        }
        match &self.missing {
            Some(missing) => bail!("{}", missing(&repo.host)),
            None => bail!("no token for {}", repo.host),
        }
    }

    fn signer(&self, host: &str) -> Option<&Signer> {
        self.logins.get(host).or_else(|| self.fallback.get(host))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Default for Account {
    fn default() -> Self {
        Self::user(Logins::default(), crate::test_support::client())
    }
}

#[cfg(test)]
mod tests;
