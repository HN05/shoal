//! The OpenID Connect provider the gateway signs people in with, as a
//! confidential client: its discovery, its authorization URL and the
//! account a sign-in's code stands for.
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, de::DeserializeOwned};
use shoal_http::{Method, header};
use shoal_protocol::gateway;
use tokio::sync::OnceCell;
use url::Url;

/// The most bytes the gateway reads of a provider's answer.
const MOST_ANSWER_BYTES: usize = 64 * 1024;

/// How long the gateway waits for the whole of a provider's answer.
const ANSWER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) struct Provider {
    http: shoal_http::Client,
    settings: gateway::Provider,
    /// Read once the first sign-in needs them, and again after a failure.
    endpoints: OnceCell<Endpoints>,
}

/// The provider's endpoints, as its discovery document names them.
#[derive(Debug, Deserialize)]
struct Endpoints {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    userinfo_endpoint: String,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
}

#[derive(Deserialize)]
struct UserInfo {
    preferred_username: Option<String>,
}

impl Provider {
    pub(crate) fn new(http: shoal_http::Client, settings: gateway::Provider) -> Self {
        Self {
            http,
            settings,
            endpoints: OnceCell::new(),
        }
    }

    /// Where the browser signs in, returning to `redirect` with the
    /// gateway's `state`, its PKCE `challenge` covering the code.
    pub(crate) async fn authorization_url(
        &self,
        redirect: &str,
        state: &str,
        challenge: &str,
    ) -> Result<String> {
        let endpoints = self.endpoints().await?;
        let mut url = Url::parse(&endpoints.authorization_endpoint)
            .context("the provider's authorization_endpoint is no URL")?;
        url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", self.settings.client_id.as_str()),
            ("redirect_uri", redirect),
            ("scope", "openid profile"),
            ("state", state),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
        ]);
        Ok(url.into())
    }

    /// The username, OpenID Connect's `preferred_username`, that signed in
    /// with `code`, which came back to `redirect` for the sign-in whose
    /// PKCE verifier is `verifier`.
    pub(crate) async fn account(
        &self,
        code: &str,
        redirect: &str,
        verifier: &str,
    ) -> Result<String> {
        let endpoints = self.endpoints().await?;
        let tokens = self.exchange(endpoints, code, redirect, verifier).await?;
        let info = self.user_info(endpoints, &tokens).await?;
        (info.preferred_username.filter(|name| !name.is_empty()))
            .context("the provider names no preferred_username for the account")
    }

    /// The provider's tokens for `code`, as a confidential client.
    async fn exchange(
        &self,
        endpoints: &Endpoints,
        code: &str,
        redirect: &str,
        verifier: &str,
    ) -> Result<Tokens> {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect),
                ("code_verifier", verifier),
            ])
            .finish();
        let request = (self.http.request(Method::POST, &endpoints.token_endpoint))
            .basic_auth(
                &self.settings.client_id,
                Some(self.settings.client_secret.expose()),
            )
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ACCEPT, "application/json")
            .body(form);
        self.answer(request, "token").await
    }

    /// What the provider says of the account `tokens` stand for.
    async fn user_info(&self, endpoints: &Endpoints, tokens: &Tokens) -> Result<UserInfo> {
        let request = (self.http.request(Method::GET, &endpoints.userinfo_endpoint))
            .bearer_auth(&tokens.access_token)
            .header(header::ACCEPT, "application/json");
        self.answer(request, "userinfo").await
    }

    /// The provider's endpoints, discovered once, refused once this
    /// caller waited [`ANSWER_TIMEOUT`] for them: sign-ins that queue
    /// behind a stalled discovery would each wait for the one before.
    async fn endpoints(&self) -> Result<&Endpoints> {
        let discovered = self.endpoints.get_or_try_init(|| self.discover());
        (tokio::time::timeout(ANSWER_TIMEOUT, discovered).await).map_err(|_| {
            anyhow::anyhow!(
                "the provider's discovery did not answer within {}s",
                ANSWER_TIMEOUT.as_secs()
            )
        })?
    }

    /// The endpoints the issuer's discovery document names, refused when it
    /// names another issuer.
    async fn discover(&self) -> Result<Endpoints> {
        let issuer = &self.settings.issuer;
        let url = issuer.join("/.well-known/openid-configuration");
        let request = self.http.request(Method::GET, &url);
        let endpoints: Endpoints = self.answer(request, "discovery").await?;
        ensure!(
            endpoints.issuer.trim_end_matches('/') == issuer.as_str(),
            "the provider's discovery document names the issuer {}, not {issuer}",
            endpoints.issuer
        );
        Ok(endpoints)
    }

    /// The JSON the provider answers `request` with, at its endpoint `what`,
    /// refused once the whole answer takes longer than [`ANSWER_TIMEOUT`]:
    /// a sign-in waiting on a stalled provider holds its connection.
    async fn answer<T: DeserializeOwned>(
        &self,
        request: shoal_http::RequestBuilder,
        what: &str,
    ) -> Result<T> {
        let answered = tokio::time::timeout(ANSWER_TIMEOUT, self.read(request, what)).await;
        answered.map_err(|_| {
            anyhow::anyhow!(
                "the provider's {what} endpoint did not answer within {}s",
                ANSWER_TIMEOUT.as_secs()
            )
        })?
    }

    /// The JSON the provider answers `request` with, at its endpoint `what`.
    async fn read<T: DeserializeOwned>(
        &self,
        request: shoal_http::RequestBuilder,
        what: &str,
    ) -> Result<T> {
        let request = request.build()?;
        let response = (self.http.send(request).await)
            .with_context(|| format!("reach the provider's {what} endpoint"))?;
        let status = response.status();
        let body = shoal_http::read_body(response, MOST_ANSWER_BYTES).await?;
        ensure!(
            status.is_success(),
            "the provider's {what} endpoint answered {status}: {}",
            String::from_utf8_lossy(&body)
        );
        serde_json::from_slice(&body)
            .with_context(|| format!("the provider's {what} endpoint answered invalid JSON"))
    }
}

#[cfg(test)]
mod tests;
