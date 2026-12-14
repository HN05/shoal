//! The gateway end to end: an app on another origin signs in through it,
//! with a stand-in provider, and calls the test daemon through its relay.
use std::collections::HashMap;

use futures_util::{SinkExt as _, StreamExt as _};
use shoal_daemon::test_daemon::TestDaemon;
use shoal_http::{Method, header};
use shoal_protocol::{
    apps::store::AppScope,
    gateway::{Settings, TokenAnswer, WebUrl},
    protocol::{AppMethod, Body, Request as DaemonRequest, Response as DaemonResponse},
};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};

use super::*;

mod client;
mod page;
mod provider;

const ORIGIN: &str = "https://quay.example.com";
const REDIRECT: &str = "https://quay.example.com/signed-in";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// A daemon, the provider and a gateway between them and an app.
struct Fixture {
    daemon: TestDaemon,
    provider: provider::StandIn,
    gateway: String,
    http: shoal_http::Client,
}

/// Where a step of the sign-in sent the browser.
enum Step {
    Redirected(String),
    Page(String),
}

impl Fixture {
    /// A gateway that lets `HN05` in, whose provider signs `account` in.
    async fn start(account: &str) -> Self {
        let provider = provider::StandIn::start(account).await;
        let issuer = provider.issuer.clone();
        Self::reaching(provider, &issuer).await
    }

    /// A gateway that lets `HN05` in and finds its provider at `issuer`.
    async fn reaching(provider: provider::StandIn, issuer: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self::listening(provider, issuer, listener).await
    }

    /// A gateway on `listener` that lets `HN05` in and finds its provider
    /// at `issuer`.
    async fn listening(provider: provider::StandIn, issuer: &str, listener: TcpListener) -> Self {
        let daemon = TestDaemon::start().await;
        let gateway = format!("http://{}", listener.local_addr().unwrap());
        let settings = Settings {
            listen: listener.local_addr().unwrap(),
            url: gateway.parse::<WebUrl>().unwrap(),
            accounts: vec!["HN05".into()],
            provider: shoal_protocol::gateway::Provider {
                issuer: issuer.parse().unwrap(),
                client_id: provider::CLIENT_ID.into(),
                client_secret: provider::CLIENT_SECRET.to_owned().into(),
            },
        };
        let startup = Startup {
            credential: daemon.gateway_credential(),
            settings,
        };
        let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
        let paths = daemon.manager.paths.clone();
        tokio::spawn(serve(paths, http.clone(), startup, listener));
        Self {
            daemon,
            provider,
            gateway,
            http,
        }
    }

    /// Where a GET of `url` sends the browser.
    async fn get(&self, url: &str) -> Step {
        let request = self.http.request(Method::GET, url).build().unwrap();
        self.step(request).await
    }

    /// Where posting `form` to `url` from `origin` sends the browser.
    async fn post(
        &self,
        url: &str,
        form: &[(&str, &str)],
        origin: Option<&str>,
    ) -> shoal_http::Response {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let mut request = (self.http.request(Method::POST, url))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body);
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        self.http.send(request.build().unwrap()).await.unwrap()
    }

    async fn step(&self, request: shoal_http::Request) -> Step {
        let response = self.http.send(request).await.unwrap();
        if let Some(location) = response.headers().get(header::LOCATION) {
            return Step::Redirected(location.to_str().unwrap().to_owned());
        }
        let body = shoal_http::read_body(response, 1 << 20).await.unwrap();
        Step::Page(String::from_utf8(body).unwrap())
    }

    /// Where the app starts its sign-in.
    fn authorize_url(&self) -> String {
        let mut authorize = url::Url::parse(&format!("{}/authorize", self.gateway)).unwrap();
        authorize.query_pairs_mut().extend_pairs([
            ("client_id", ORIGIN),
            ("redirect_uri", REDIRECT),
            ("response_type", "code"),
            (
                "code_challenge",
                &shoal_protocol::gateway::pkce_challenge(VERIFIER),
            ),
            ("code_challenge_method", "S256"),
            ("state", "app-state"),
            ("device_name", "Quay in Firefox"),
        ]);
        authorize.into()
    }

    /// Start a sign-in from the app and follow it through the provider back
    /// to the gateway, to where the gateway then sends the browser.
    async fn sign_in(&self) -> Step {
        let Step::Redirected(to_provider) = self.get(&self.authorize_url()).await else {
            panic!("the gateway sent the browser nowhere");
        };
        assert!(
            to_provider.starts_with(&self.provider.issuer),
            "{to_provider}"
        );
        let Step::Redirected(back) = self.get(&to_provider).await else {
            panic!("the provider sent the browser nowhere");
        };
        self.get(&back).await
    }

    /// Decide `decision` on the approval `page` shows.
    async fn decide(&self, page: &str, decision: &str) -> String {
        let token = page
            .split(r#"name="approval" value=""#)
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("no approval form in {page}"));
        let approve = format!("{}/approve", self.gateway);
        let form = [("approval", token), ("decision", decision)];
        let response = self.post(&approve, &form, None).await;
        let location = &response.headers()[header::LOCATION];
        location.to_str().unwrap().to_owned()
    }

    /// The tokens the code `redirect` carries buys from the app's origin.
    async fn tokens(&self, redirect: &str) -> TokenAnswer {
        let code = returned(redirect)["code"].clone();
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("code_verifier", VERIFIER),
            ("redirect_uri", REDIRECT),
            ("client_id", ORIGIN),
        ];
        let response = self
            .post(&format!("{}/token", self.gateway), &form, Some(ORIGIN))
            .await;
        let allowed = &response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN];
        assert_eq!(allowed, ORIGIN);
        let body = shoal_http::read_body(response, 1 << 20).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// The answer to `request`, sent over the relay as the device whose
    /// access token is `access`, from the app's origin.
    async fn relayed(&self, access: &str, request: &DaemonRequest) -> Body {
        let relay = self.gateway.replace("http://", "ws://") + "/relay";
        let mut opening = relay.into_client_request().unwrap();
        opening
            .headers_mut()
            .insert("origin", ORIGIN.parse().unwrap());
        let (mut socket, _) = tokio_tungstenite::connect_async(opening).await.unwrap();
        socket.send(Message::text(access)).await.unwrap();
        let frame = protocol::frame(request).unwrap();
        socket.send(Message::binary(frame)).await.unwrap();
        let mut answered = protocol::FrameBuffer::default();
        loop {
            if let Some(response) = answered.take_value::<DaemonResponse>().unwrap() {
                return response.body;
            }
            match socket.next().await.unwrap().unwrap() {
                Message::Binary(bytes) => answered.extend(&bytes),
                Message::Close(_) => panic!("the relay closed without an answer"),
                _ => {}
            }
        }
    }
}

/// The query the app's redirect `location` carries back.
fn returned(location: &str) -> HashMap<String, String> {
    assert!(location.starts_with(REDIRECT), "{location}");
    let url = url::Url::parse(location).unwrap();
    url.query_pairs().into_owned().collect()
}

fn own_entries() -> DaemonRequest {
    DaemonRequest::new(AppMethod::ListAppEntries {
        app: "quay".parse().unwrap(),
        scope: AppScope::Device,
        prefix: Default::default(),
    })
}

#[tokio::test]
async fn an_app_on_another_origin_signs_in_approves_its_client_and_calls_shoal() {
    let fixture = Fixture::start("HN05").await;

    let Step::Page(approval) = fixture.sign_in().await else {
        panic!("a new client's sign-in asks for approval");
    };
    assert!(approval.contains("Allow quay.example.com"), "{approval}");
    let redirect = fixture.decide(&approval, "allow").await;
    assert_eq!(returned(&redirect)["state"], "app-state");
    let tokens = fixture.tokens(&redirect).await;

    let answered = fixture
        .relayed(tokens.access_token.expose(), &own_entries())
        .await;
    assert!(
        matches!(&answered, Body::AppEntries(entries) if entries.is_empty()),
        "{answered:?}"
    );
    let devices = fixture.daemon.manager.devices.list();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].devices[0].id, tokens.device);
}

#[tokio::test]
async fn a_second_sign_in_from_an_approved_client_asks_nothing() {
    let fixture = Fixture::start("HN05").await;
    let Step::Page(approval) = fixture.sign_in().await else {
        panic!("a new client's sign-in asks for approval");
    };
    fixture.decide(&approval, "allow").await;

    let Step::Redirected(redirect) = fixture.sign_in().await else {
        panic!("an approved client's sign-in asks again");
    };
    let first = fixture.tokens(&redirect).await;
    let renewal = [
        ("grant_type", "refresh_token"),
        ("refresh_token", first.refresh_token.expose()),
    ];
    let token = format!("{}/token", fixture.gateway);
    let renewed = fixture.post(&token, &renewal, Some(ORIGIN)).await;
    assert_eq!(renewed.status(), 200);
}

#[tokio::test]
async fn an_account_outside_the_list_is_refused() {
    let fixture = Fixture::start("intruder").await;

    let Step::Redirected(redirect) = fixture.sign_in().await else {
        panic!("the refusal returns to the app");
    };

    let returned = returned(&redirect);
    assert_eq!(returned["error"], "access_denied");
    assert!(
        returned["error_description"].contains("intruder"),
        "{returned:?}"
    );
    assert!(fixture.daemon.manager.devices.list().is_empty());
}

#[tokio::test]
async fn a_client_the_user_denies_is_recorded_nowhere_and_asked_again() {
    let fixture = Fixture::start("HN05").await;
    let Step::Page(approval) = fixture.sign_in().await else {
        panic!("a new client's sign-in asks for approval");
    };

    let redirect = fixture.decide(&approval, "deny").await;

    assert_eq!(returned(&redirect)["error"], "access_denied");
    assert!(fixture.daemon.manager.devices.list().is_empty());
    assert!(matches!(fixture.sign_in().await, Step::Page(_)));
}

#[tokio::test]
async fn a_page_of_an_unapproved_origin_reads_no_tokens() {
    let fixture = Fixture::start("HN05").await;
    let token = format!("{}/token", fixture.gateway);
    let form = [("grant_type", "refresh_token"), ("refresh_token", "x")];

    let refused = fixture
        .post(&token, &form, Some("https://evil.example.com"))
        .await;

    assert_eq!(refused.status(), 403);
    assert!(
        refused
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
}

#[tokio::test]
async fn a_provider_the_gateway_cannot_reach_returns_the_failure_to_the_app() {
    let provider = provider::StandIn::start("HN05").await;
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let unreachable = format!("http://{}", reserved.local_addr().unwrap());
    let fixture = Fixture::reaching(provider, &unreachable).await;

    let Step::Redirected(redirect) = fixture.get(&fixture.authorize_url()).await else {
        panic!("the failure returns to the app");
    };

    let returned = returned(&redirect);
    assert_eq!(returned["error"], "server_error");
    assert_eq!(returned["state"], "app-state");
}

#[tokio::test]
async fn a_sign_in_the_app_asks_for_wrongly_returns_why_to_the_app() {
    let fixture = Fixture::start("HN05").await;
    let plain = fixture
        .authorize_url()
        .replace("code_challenge_method=S256", "code_challenge_method=plain");

    let Step::Redirected(redirect) = fixture.get(&plain).await else {
        panic!("the refusal returns to the app");
    };

    let returned = returned(&redirect);
    assert_eq!(returned["error"], "invalid_request");
    assert_eq!(returned["state"], "app-state");
}
