//! The logins an account signs in to forge hosts with.
use std::collections::HashMap;

use anyhow::{Result, ensure};
use futures_util::future::BoxFuture;
use tokio::sync::OnceCell;

use crate::{backends::ForgeKind, transport::backend::SignIn};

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

    /// The login for `host`, whatever its letter case.
    pub fn get(&self, host: &str) -> Option<&Signer> {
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
pub struct Signer {
    login: Login,
    token: OnceCell<String>,
}

impl Signer {
    /// The Authorization header value that signs a request to a `kind`
    /// forge in.
    pub async fn authorization(&self, kind: ForgeKind) -> Result<String> {
        let token = self.token().await?;
        Ok(kind.authorization(token, self.login.email.as_deref()))
    }

    /// What Git signs in to a `kind` forge with over HTTPS.
    pub async fn git_login(&self, kind: ForgeKind) -> Result<GitLogin> {
        Ok(GitLogin {
            username: kind.git_username(),
            password: self.token().await?.to_owned(),
        })
    }

    /// Tell the login's token that the forge refused it.
    pub fn refused(&self) {
        self.login.token.refused();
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

#[cfg(test)]
mod tests;
