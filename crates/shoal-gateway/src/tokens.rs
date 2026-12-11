//! The token endpoint: an app exchanges its code, or its renewal token, for
//! its device's tokens.
use std::collections::HashMap;

use anyhow::{Context as _, Result};
use hyper::StatusCode;
use serde::Serialize;
use shoal_protocol::{
    devices::{DeviceTokens, RenewalToken},
    gateway::TokenAnswer,
    protocol::{ErrorCode, RemoteError},
    time::UnixTime,
};

use crate::{
    Gateway,
    responses::{self, Answer},
    sign_in::{self, Exchange},
};

/// OAuth's error answer.
#[derive(Serialize)]
struct Refused {
    error: &'static str,
    error_description: String,
}

/// How the exchange failed, as OAuth names it.
enum Failure {
    /// The code, verifier or renewal token is not one Shoal accepts.
    Grant(anyhow::Error),
    /// The request names no grant the endpoint takes, or misses a field.
    Request(anyhow::Error),
    /// Shoal could not answer.
    Server(anyhow::Error),
}

impl Gateway {
    /// The tokens `form` asks for: those of a new device for a code, or a
    /// device's next ones for its renewal token.
    pub(crate) async fn tokens(&self, form: &HashMap<String, String>) -> Answer {
        let tokens = match form.get("grant_type").map(String::as_str) {
            Some("authorization_code") => self.signed_in(form).await,
            Some("refresh_token") => self.renewed(form).await,
            _ => Err(Failure::Request(anyhow::anyhow!(
                "grant_type is authorization_code or refresh_token"
            ))),
        };
        match tokens {
            Ok(tokens) => {
                responses::json(StatusCode::OK, &TokenAnswer::of(tokens, UnixTime::now()))
            }
            Err(failure) => failure.answer(),
        }
    }

    /// A new device's tokens for the code `form` presents.
    async fn signed_in(&self, form: &HashMap<String, String>) -> Result<DeviceTokens, Failure> {
        let exchange = exchange(form).map_err(Failure::Request)?;
        let code = field(form, "code").map_err(Failure::Request)?;
        let granted =
            sign_in::exchanged(self.take_code(code), &exchange).map_err(Failure::Grant)?;
        let authorization = granted.authorization;
        let signed_in = shoal_client::devices::sign_in(
            &self.daemon,
            authorization.client,
            granted.account,
            authorization.name,
        );
        signed_in.await.map_err(refusal)
    }

    /// A device's next tokens for the renewal token `form` presents.
    async fn renewed(&self, form: &HashMap<String, String>) -> Result<DeviceTokens, Failure> {
        let renewal = field(form, "refresh_token").map_err(Failure::Request)?;
        let renewal = RenewalToken::from(renewal.clone());
        let renewed = shoal_client::devices::renew(&self.daemon, renewal);
        renewed.await.map_err(refusal)
    }
}

fn exchange(form: &HashMap<String, String>) -> Result<Exchange> {
    Ok(Exchange {
        client: field(form, "client_id")?.clone(),
        redirect: field(form, "redirect_uri")?.clone(),
        verifier: field(form, "code_verifier")?.clone(),
    })
}

fn field<'a>(form: &'a HashMap<String, String>, name: &str) -> Result<&'a String> {
    form.get(name)
        .with_context(|| format!("the request names no {name}"))
}

/// The daemon's refusal `error`: a token it does not accept, which signs
/// the app out, or a failure to answer.
fn refusal(error: anyhow::Error) -> Failure {
    let signed_out = (error.downcast_ref::<RemoteError>())
        .is_some_and(|remote| remote.code == ErrorCode::SignedOut);
    match signed_out {
        true => Failure::Grant(error),
        false => Failure::Server(error),
    }
}

impl Failure {
    fn answer(self) -> Answer {
        let (status, error, cause) = match self {
            Self::Grant(cause) => (StatusCode::BAD_REQUEST, "invalid_grant", cause),
            Self::Request(cause) => (StatusCode::BAD_REQUEST, "invalid_request", cause),
            Self::Server(cause) => (StatusCode::SERVICE_UNAVAILABLE, "server_error", cause),
        };
        let refused = Refused {
            error,
            error_description: format!("{cause:#}"),
        };
        responses::json(status, &refused)
    }
}
