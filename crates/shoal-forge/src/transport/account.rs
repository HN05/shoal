//! Whose credentials a forge request uses.
use std::collections::HashMap;

use anyhow::{Result, bail, ensure};
use futures_util::future::BoxFuture;
use tokio::sync::OnceCell;

use crate::transport::{http::Signature, memory::Memory};
use shoal_forge_types::{ForgeRepo, backends::ForgeKind, transport::backend::SignIn};
/// Fetches the token of one login, such as by running a command; the
/// caller owns where it comes from and what a failure names.
pub trait Token: Send + Sync {
    fn fetch(&self) -> BoxFuture<'_, Result<String>>;

    /// The forge refused the token fetched, answering 401.
    fn refused(&self) {}
}

/// How an account signs in to one host.
pub struct Login {
    pub token: Box<dyn Token>,
    /// The account an API token belongs to, for a forge that signs in
    /// with both.
    pub email: Option<String>,
}

/// A login Git sends over HTTPS: the username the forge takes with a
/// token, and the token as the password.
pub struct GitLogin {
    pub username: &'static str,
    pub password: String,
}

/// What a request without a login for a host says: which token is
/// missing and where to set it.
pub type Missing = Box<dyn Fn(&str) -> String + Send + Sync>;

/// An account's logins by host.
#[derive(Default)]
pub struct Logins(HashMap<String, Signer>);

impl Logins {
    /// Sign in to `host`, as remotes name it, with `login`.
    pub fn insert(&mut self, host: &str, login: Login) {
        let signer = Signer {
            login,
            token: OnceCell::new(),
        };
        self.0.insert(host.to_ascii_lowercase(), signer);
    }

    /// The hosts it signs in to, as [`Self::insert`] took them.
    pub fn hosts(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    fn get(&self, host: &str) -> Option<&Signer> {
        self.0.get(&host.to_ascii_lowercase())
    }

    /// The token of the login for `host`, or none without one.
    pub async fn token(&self, host: &str) -> Result<Option<&str>> {
        match self.get(host) {
            Some(signer) => signer.token().await.map(Some),
            None => Ok(None),
        }
    }
}

/// A login and its token, fetched once for the account's requests and
/// never kept beyond it.
struct Signer {
    login: Login,
    token: OnceCell<String>,
}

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
        signer.authorization(repo.kind()).await.map(Some)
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
        let token = self.own_signer(repo)?.token().await?;
        Ok(GitLogin {
            username: repo.kind().git_username(),
            password: token.to_owned(),
        })
    }

    /// Tell the token the account signs in to `host` with that the forge
    /// refused it.
    pub(crate) fn refused(&self, host: &str) {
        if let Some(signer) = self.signer(host) {
            signer.login.token.refused();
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

impl Signer {
    /// The header that signs a request to a `kind` forge in.
    async fn authorization(&self, kind: ForgeKind) -> Result<Signature> {
        let token = self.token().await?;
        let value = kind.authorization(token, self.login.email.as_deref());
        Ok(vec![("authorization", value)])
    }

    /// The login's token, fetched once. It goes into a header and a Git
    /// credential, so anything but a plain token is refused.
    async fn token(&self) -> Result<&str> {
        let token = self
            .token
            .get_or_try_init(|| self.login.token.fetch())
            .await?;
        let token = token.trim();
        ensure!(
            !token.is_empty()
                && token
                    .chars()
                    .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\')),
            "the token is empty or has an unexpected format"
        );
        Ok(token)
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
