//! The sign-in's decisions, each a pure function over the request and
//! what the sign-in kept of its earlier steps.
use std::collections::HashMap;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::{
    devices::{ClientId, DeviceName},
    gateway::pkce_challenge,
};
use url::Url;

/// What an app asks for when it starts a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Authorization {
    pub(crate) client: ClientId,
    pub(crate) redirect: Redirect,
    /// The app's own `state`, which comes back with the code.
    pub(crate) state: String,
    /// PKCE's `S256` challenge of the verifier the app keeps.
    pub(crate) challenge: String,
    /// The name the app gives its device.
    pub(crate) name: DeviceName,
}

/// Where a sign-in returns to the app: a URL its client owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Redirect(Url);

/// A code the gateway gave an app, which it exchanges for its device's
/// tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Granted {
    pub(crate) authorization: Authorization,
    /// The provider's username that signed in.
    pub(crate) account: String,
}

/// What an app presents to exchange its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Exchange {
    pub(crate) client: String,
    pub(crate) redirect: String,
    pub(crate) verifier: String,
}

/// The fewest and most characters of a PKCE verifier, and so of its
/// challenge's text.
const CHALLENGE_CHARS: std::ops::RangeInclusive<usize> = 43..=128;

/// Why the gateway refuses to start a sign-in.
#[derive(Debug)]
pub(crate) enum Refused {
    /// Its return address cannot be trusted, so only a page can say why.
    Untrusted(anyhow::Error),
    /// Its return address is trusted, so the app hears why there, with the
    /// state it sent, if any.
    Invalid {
        redirect: Redirect,
        state: Option<String>,
        error: anyhow::Error,
    },
}

/// The sign-in `query` asks for: untrusted for a client it does not name or
/// a redirect its client does not own, and otherwise invalid for a missing
/// field or a challenge other than `S256`.
pub(crate) fn authorization(query: &HashMap<String, String>) -> Result<Authorization, Refused> {
    let field = |name: &str| {
        (query.get(name).filter(|value| !value.is_empty()))
            .with_context(|| format!("the sign-in names no {name}"))
    };
    let trusted = || {
        let client: ClientId = field("client_id")?.parse()?;
        let redirect = redirect_of(&client, field("redirect_uri")?)?;
        anyhow::Ok((client, redirect))
    };
    let (client, redirect) = trusted().map_err(Refused::Untrusted)?;
    requested(client, redirect.clone(), field).map_err(|error| Refused::Invalid {
        redirect,
        state: query
            .get("state")
            .filter(|state| !state.is_empty())
            .cloned(),
        error,
    })
}

/// The sign-in that `field` reads for `client`, which returns to
/// `redirect`, refused for a missing field or a challenge other than
/// `S256`.
fn requested<'a>(
    client: ClientId,
    redirect: Redirect,
    field: impl Fn(&str) -> Result<&'a String>,
) -> Result<Authorization> {
    ensure!(
        field("response_type")? == "code",
        "the sign-in asks for a response_type other than code"
    );
    ensure!(
        field("code_challenge_method")? == "S256",
        "the sign-in's code_challenge_method is not S256"
    );
    let challenge = field("code_challenge")?;
    ensure!(
        CHALLENGE_CHARS.contains(&challenge.len()),
        "the sign-in's code_challenge is not a S256 challenge"
    );
    Ok(Authorization {
        client,
        redirect,
        state: field("state")?.clone(),
        challenge: challenge.clone(),
        name: field("device_name")?.parse()?,
    })
}

/// `uri` as the redirect of `client`: a URL of a web client's origin, or a
/// native app's own scheme, its app ID.
fn redirect_of(client: &ClientId, uri: &str) -> Result<Redirect> {
    let url = Url::parse(uri).with_context(|| format!("the redirect_uri {uri} is no URL"))?;
    ensure!(
        url.fragment().is_none(),
        "the redirect_uri {uri} has a fragment"
    );
    let owned = match client {
        ClientId::Origin(origin) => url.origin().ascii_serialization() == *origin,
        ClientId::App(app) => url.scheme() == app.to_ascii_lowercase(),
    };
    if !owned {
        bail!("the redirect_uri {uri} does not belong to the client {client}");
    }
    Ok(Redirect(url))
}

impl Redirect {
    /// This URL with `parameters` added to its query.
    pub(crate) fn with(&self, parameters: &[(&str, &str)]) -> String {
        let mut url = self.0.clone();
        url.query_pairs_mut().extend_pairs(parameters);
        url.into()
    }
}

/// What the user decides on a new client's approval page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    Allow,
    Deny,
}

impl std::str::FromStr for Decision {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        match text {
            "allow" => Ok(Self::Allow),
            "deny" => Ok(Self::Deny),
            other => bail!("the approval's decision is allow or deny, not {other}"),
        }
    }
}

/// Whether `account`, the provider's username, may sign in.
pub(crate) fn allowed(accounts: &[String], account: &str) -> bool {
    accounts.iter().any(|allowed| allowed == account)
}

/// The code `granted`, which `exchange` presents: refused for a code the
/// gateway did not give or gave another client or redirect, and for a
/// verifier whose challenge is not the one the sign-in started with.
pub(crate) fn exchanged(granted: Option<Granted>, exchange: &Exchange) -> Result<Granted> {
    let granted = granted.context("the code is unknown, used or expired")?;
    let authorization = &granted.authorization;
    ensure!(
        exchange.client == authorization.client.as_str()
            && Url::parse(&exchange.redirect).is_ok_and(|url| url == authorization.redirect.0),
        "the code was given to another client or redirect_uri"
    );
    ensure!(
        pkce_challenge(&exchange.verifier) == authorization.challenge,
        "the code_verifier does not match the sign-in's code_challenge"
    );
    Ok(granted)
}

#[cfg(test)]
mod tests;
