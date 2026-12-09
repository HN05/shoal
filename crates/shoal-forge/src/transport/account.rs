//! Whose credentials a forge request uses.
use anyhow::{Result, bail};

use crate::transport::{http::Signature, memory::Memory};
use shoal_forge_types::{
    ForgeRepo,
    transport::account::{GitLogin, Logins, Missing, Signer},
};

pub struct Account {
    /// The client every request goes out through.
    http: shoal_http::Client,
    logins: Logins,
    /// The user's tokens, which an agent reads with from hosts it has none
    /// of its own for.
    fallback: Logins,
    /// What earlier requests as this account taught.
    memory: Memory,
    /// What a change says for a host the account has no login for.
    missing: Option<Missing>,
}

impl Account {
    /// The user's account, sending through `http`.
    pub fn user(logins: Logins, http: shoal_http::Client) -> Self {
        Self {
            http,
            logins,
            fallback: Logins::default(),
            memory: Memory::default(),
            missing: None,
        }
    }

    /// An agent's account, sending through `http`; it reads from hosts it
    /// has no token for with the user's, as the agent itself would, but
    /// changes nothing there.
    pub fn agent(agent: Logins, user: Logins, http: shoal_http::Client) -> Self {
        Self {
            fallback: user,
            ..Self::user(agent, http)
        }
    }

    /// This account, sharing what its requests teach with every other
    /// account given `memory`, which must act as the same account.
    pub fn remembering(self, memory: Memory) -> Self {
        Self { memory, ..self }
    }

    /// This account, refusing a change to a host it has no login for
    /// with what `missing` says for that host.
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

    /// The header that signs a request to `repo`'s host in, or none
    /// without a token, which reaches only public repositories.
    pub(crate) async fn authorization(&self, repo: &ForgeRepo) -> Result<Option<Signature>> {
        let Some(signer) = self.signer(&repo.host) else {
            return Ok(None);
        };
        let value = signer.authorization(repo.kind()).await?;
        Ok(Some(vec![("authorization", value)]))
    }

    /// Refuse a change to `repo` without the account's own login for its
    /// host, saying which token is missing: an agent's changes never go out
    /// with the user's login it reads with.
    pub(crate) fn require_login(&self, repo: &ForgeRepo) -> Result<()> {
        self.own_signer(repo).map(drop)
    }

    /// What Git signs in to `repo`'s host with over HTTPS as this account,
    /// which needs a login of its own there, as [`Self::require_login`]
    /// does.
    pub async fn git_login(&self, repo: &ForgeRepo) -> Result<GitLogin> {
        self.own_signer(repo)?.git_login(repo.kind()).await
    }

    /// Tell the token the account signs in to `host` with that the forge
    /// refused it.
    pub(crate) fn refused(&self, host: &str) {
        if let Some(signer) = self.signer(host) {
            signer.refused();
        }
    }

    /// Whether the account has a login of its own for `repo`'s host.
    pub fn has_login(&self, repo: &ForgeRepo) -> bool {
        self.logins.get(&repo.host).is_some()
    }

    /// The hosts the account polls items on for other machines at `now`:
    /// those it has a login of its own for, whose forge neither limits its
    /// requests nor lately refused its login.
    pub fn polled_hosts(&self, now: shoal_time::UnixTime) -> Vec<String> {
        (self.logins.hosts())
            .filter(|host| self.memory.reads_for_others(host, now))
            .map(str::to_owned)
            .collect()
    }

    /// Whether the account reads `repo`'s host without a login, neither
    /// its own nor the user's.
    pub(crate) fn reads_anonymously(&self, repo: &ForgeRepo) -> bool {
        self.signer(&repo.host).is_none()
    }

    /// The account's own login for `repo`'s host, or the refusal of a
    /// change without one.
    fn own_signer(&self, repo: &ForgeRepo) -> Result<&Signer> {
        if let Some(signer) = self.logins.get(&repo.host) {
            return Ok(signer);
        }
        match &self.missing {
            Some(missing) => bail!("{}", missing(&repo.host)),
            None => bail!("no token for {}", repo.host),
        }
    }

    /// The login for `host`: the account's own, else the user's.
    fn signer(&self, host: &str) -> Option<&Signer> {
        self.logins.get(host).or_else(|| self.fallback.get(host))
    }
}

/// An anonymous account that sends directly, for tests.
#[cfg(any(test, feature = "test-support"))]
impl Default for Account {
    fn default() -> Self {
        Self::user(Logins::default(), crate::test_support::client())
    }
}

#[cfg(test)]
mod tests;
