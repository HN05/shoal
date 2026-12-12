//! The sign-in: OAuth's authorization code flow with PKCE between an app
//! and the gateway, around the gateway's own sign-in with its provider and
//! the approval of a new client.
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use hyper::StatusCode;
use shoal_protocol::gateway::paths;

use crate::{
    Gateway, pages, random,
    responses::{self, Answer},
};

mod decide;
mod pending;

use decide::{Authorization, Decision, Redirect, Refused};
pub(crate) use decide::{Exchange, Granted, exchanged};
use pending::Pending;

/// How long a person has to sign in with the provider, and then to decide
/// on a new client.
const STEP_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// How long an app has to exchange its code.
const CODE_LIFETIME: Duration = Duration::from_secs(60);

/// The sign-ins under way, which a restart of the gateway loses.
pub(crate) struct SignIns {
    /// Sent to the provider, under the gateway's `state`.
    started: Pending<Started>,
    /// Shown the approval page, under the token its form posts.
    approving: Pending<Approving>,
    /// Given a code, under the code.
    codes: Pending<Granted>,
}

struct Started {
    authorization: Authorization,
    /// The PKCE verifier of the gateway's sign-in with the provider.
    verifier: String,
}

struct Approving {
    authorization: Authorization,
    account: String,
}

impl Default for SignIns {
    fn default() -> Self {
        Self::with_room(pending::MOST_KEPT)
    }
}

impl SignIns {
    /// Sign-ins that keep at most `most` steps of each kind.
    fn with_room(most: usize) -> Self {
        Self {
            started: Pending::lasting(STEP_LIFETIME, most),
            approving: Pending::lasting(STEP_LIFETIME, most),
            codes: Pending::lasting(CODE_LIFETIME, most),
        }
    }
}

/// How the sign-in failed, as OAuth tells the app.
#[derive(Debug, Clone, Copy)]
enum Failure {
    InvalidRequest,
    AccessDenied,
    ServerError,
}

impl Failure {
    fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::AccessDenied => "access_denied",
            Self::ServerError => "server_error",
        }
    }
}

impl Gateway {
    /// Start the sign-in `query` asks for by sending the browser to the
    /// provider. A request whose redirect cannot be trusted shows why
    /// instead, and a provider the gateway cannot reach returns to the app.
    pub(crate) async fn authorize(&self, query: &HashMap<String, String>) -> Answer {
        let authorization = match decide::authorization(query) {
            Ok(authorization) => authorization,
            Err(Refused::Untrusted(error)) => {
                return problem(StatusCode::BAD_REQUEST, &format!("{error:#}"));
            }
            Err(Refused::Invalid {
                redirect,
                state,
                error,
            }) => {
                let message = format!("{error:#}");
                return returned_failed(
                    &redirect,
                    state.as_deref(),
                    Failure::InvalidRequest,
                    &message,
                );
            }
        };
        match self.send_to_provider(authorization.clone()).await {
            Ok(location) => responses::redirect(&location),
            Err(error) => failed(&authorization, Failure::ServerError, &format!("{error:#}")),
        }
    }

    /// Go on with the sign-in the provider returned with `query`: refuse an
    /// account outside `accounts`, ask for a new client's approval, and else
    /// give the app its code.
    pub(crate) async fn returned(&self, query: &HashMap<String, String>) -> Answer {
        let started = (query.get("state")).and_then(|state| self.sign_ins.started.take(state));
        let Some(Started {
            authorization,
            verifier,
        }) = started
        else {
            return expired();
        };
        if let Some(error) = query.get("error") {
            let message = format!("the provider refused the sign-in: {error}");
            return failed(&authorization, Failure::AccessDenied, &message);
        }
        let code = query.get("code").map_or("", String::as_str);
        let callback = self.settings.url.join(paths::CALLBACK);
        let account = match self.provider.account(code, &callback, &verifier).await {
            Ok(account) => account,
            Err(error) => {
                return failed(&authorization, Failure::ServerError, &format!("{error:#}"));
            }
        };
        if !decide::allowed(&self.settings.accounts, &account) {
            let message = format!("the account {account} may not sign in to this Shoal");
            return failed(&authorization, Failure::AccessDenied, &message);
        }
        let client = shoal_client::devices::client(&self.daemon, authorization.client.clone());
        match client.await {
            Ok(Some(_)) => self.grant(authorization, account),
            Ok(None) => self.ask_approval(authorization, account),
            Err(error) => failed(&authorization, Failure::ServerError, &format!("{error:#}")),
        }
    }

    /// Record the client the approval page's `form` allows and give the app
    /// its code, or end the sign-in when it denies the client.
    pub(crate) async fn decided(&self, form: &HashMap<String, String>) -> Answer {
        let decision = match form.get("decision").map(|text| text.parse::<Decision>()) {
            Some(Ok(decision)) => decision,
            Some(Err(error)) => return problem(StatusCode::BAD_REQUEST, &format!("{error:#}")),
            None => return problem(StatusCode::BAD_REQUEST, "the approval names no decision"),
        };
        let approving =
            (form.get("approval")).and_then(|token| self.sign_ins.approving.take(token));
        let Some(Approving {
            authorization,
            account,
        }) = approving
        else {
            return expired();
        };
        if decision == Decision::Deny {
            let message = format!("you did not allow {}", authorization.client);
            return failed(&authorization, Failure::AccessDenied, &message);
        }
        let client = authorization.client.clone();
        let approved = shoal_client::devices::approve(&self.daemon, client, account.clone());
        match approved.await {
            Ok(_) => self.grant(authorization, account),
            Err(error) => failed(&authorization, Failure::ServerError, &format!("{error:#}")),
        }
    }

    /// The code `code`, once, which the token endpoint exchanges.
    pub(crate) fn take_code(&self, code: &str) -> Option<Granted> {
        self.sign_ins.codes.take(code)
    }

    /// Where the browser signs in with the provider for `authorization`.
    async fn send_to_provider(&self, authorization: Authorization) -> Result<String> {
        let verifier = random::token()?;
        let challenge = shoal_protocol::gateway::pkce_challenge(&verifier);
        let state = self.sign_ins.started.keep(Started {
            authorization,
            verifier,
        })?;
        let callback = self.settings.url.join(paths::CALLBACK);
        (self.provider)
            .authorization_url(&callback, &state, &challenge)
            .await
    }

    /// The page that asks `account` whether the new client may act as them.
    fn ask_approval(&self, authorization: Authorization, account: String) -> Answer {
        let kept = self.sign_ins.approving.keep(Approving {
            authorization: authorization.clone(),
            account: account.clone(),
        });
        let token = match kept {
            Ok(token) => token,
            Err(error) => {
                return failed(&authorization, Failure::ServerError, &format!("{error:#}"));
            }
        };
        let action = self.settings.url.join(paths::APPROVE);
        let page = pages::approval(&authorization.client, &account, &token, &action);
        responses::page(StatusCode::OK, page)
    }

    /// The app's return with a code for `account`.
    fn grant(&self, authorization: Authorization, account: String) -> Answer {
        let kept = self.sign_ins.codes.keep(Granted {
            authorization: authorization.clone(),
            account,
        });
        match kept {
            Ok(code) => {
                let parameters = [("code", code.as_str()), ("state", &authorization.state)];
                responses::redirect(&authorization.redirect.with(&parameters))
            }
            Err(error) => failed(&authorization, Failure::ServerError, &format!("{error:#}")),
        }
    }
}

/// The app's return from the sign-in of `authorization`, which failed with
/// `failure` for the reason `message`.
fn failed(authorization: &Authorization, failure: Failure, message: &str) -> Answer {
    let state = Some(authorization.state.as_str());
    returned_failed(&authorization.redirect, state, failure, message)
}

/// The app's return to `redirect`, with the `state` it sent, from a sign-in
/// that failed with `failure` for the reason `message`.
fn returned_failed(
    redirect: &Redirect,
    state: Option<&str>,
    failure: Failure,
    message: &str,
) -> Answer {
    let mut parameters = vec![("error", failure.code()), ("error_description", message)];
    parameters.extend(state.map(|state| ("state", state)));
    responses::redirect(&redirect.with(&parameters))
}

fn expired() -> Answer {
    let message = "this sign-in expired or went on already; start it again from the app";
    problem(StatusCode::BAD_REQUEST, message)
}

fn problem(status: StatusCode, message: &str) -> Answer {
    responses::page(status, pages::problem(message))
}

#[cfg(test)]
mod tests;
