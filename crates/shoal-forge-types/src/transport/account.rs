use std::collections::HashMap;

use anyhow::{Result, ensure};
use futures_util::future::BoxFuture;
use tokio::sync::OnceCell;

use crate::{backends::ForgeKind, transport::backend::SignIn};

pub trait Token: Send + Sync {
    fn fetch(&self) -> BoxFuture<'_, Result<String>>;

    fn refused(&self) {}
}

pub struct Login {
    pub token: Box<dyn Token>,
    pub email: Option<String>,
}

pub struct GitLogin {
    pub username: &'static str,
    pub password: String,
}

pub type Missing = Box<dyn Fn(&str) -> String + Send + Sync>;

#[derive(Default)]
pub struct Logins(HashMap<String, Signer>);

impl Logins {
    pub fn insert(&mut self, host: &str, login: Login) {
        let signer = Signer {
            login,
            token: OnceCell::new(),
        };
        self.0.insert(host.to_ascii_lowercase(), signer);
    }

    pub fn hosts(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn get(&self, host: &str) -> Option<&Signer> {
        self.0.get(&host.to_ascii_lowercase())
    }

    pub async fn token(&self, host: &str) -> Result<Option<&str>> {
        match self.get(host) {
            Some(signer) => signer.token().await.map(Some),
            None => Ok(None),
        }
    }
}

pub struct Signer {
    login: Login,
    token: OnceCell<String>,
}

impl Signer {
    pub async fn authorization(&self, kind: ForgeKind) -> Result<String> {
        let token = self.token().await?;
        Ok(kind.authorization(token, self.login.email.as_deref()))
    }

    pub async fn git_login(&self, kind: ForgeKind) -> Result<GitLogin> {
        Ok(GitLogin {
            username: kind.git_username(),
            password: self.token().await?.to_owned(),
        })
    }

    pub fn refused(&self) {
        self.login.token.refused();
    }

    /// The token goes into a header and a Git credential, so anything but a
    /// plain token is refused.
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
