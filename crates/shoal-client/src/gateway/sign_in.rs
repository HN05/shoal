use std::{collections::HashMap, sync::Arc};

use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use shoal_protocol::{
    devices::{ClientId, DeviceName},
    gateway::{WebUrl, paths, pkce_challenge},
};

use super::{Device, Keeper, Kept, Session, web::Refused};
use crate::platform::{Boxed, MaybeSend, MaybeSync};

/// A sign-in an app starts through a gateway, as `docs/design/gateway.md`
/// describes under Sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub gateway: WebUrl,
    /// The app's web origin, or its native app ID.
    pub client: ClientId,
    /// Where the sign-in returns: a URL of the web client's origin, or one
    /// whose scheme is the native app's ID.
    pub redirect: String,
    /// The name the app gives its device, which `shoal network ls
    /// --devices` lists.
    pub name: DeviceName,
}

/// How a platform shows the gateway's sign-in pages: a popup that posts
/// back where it returned in a browser, the system's web authentication
/// session on Apple platforms.
pub trait Browser: MaybeSend + MaybeSync {
    /// Open `url`, where the sign-in starts, and give the URL the sign-in
    /// returned to, which starts with the sign-in's redirect.
    fn authorize(&self, url: String) -> Boxed<'_, Result<String>>;
}

/// The PKCE verifier an app keeps for a sign-in and the `state` it
/// expects back.
struct Secrets {
    verifier: String,
    state: String,
}

impl Secrets {
    fn draw() -> Result<Self> {
        Ok(Self {
            verifier: random_token()?,
            state: random_token()?,
        })
    }
}

/// Sign a new device in through `sign_in`'s gateway, which `browser` shows
/// the person, and keep its tokens with `keeper`.
pub async fn sign_in(
    web: super::Web,
    browser: &dyn Browser,
    keeper: Arc<dyn Keeper>,
    sign_in: SignIn,
) -> Result<Device> {
    let secrets = Secrets::draw()?;
    let returned = browser.authorize(authorize_url(&sign_in, &secrets)).await?;
    let code = code_of(&sign_in.redirect, &returned, &secrets.state)?;
    let form = exchange_form(&sign_in, &code, &secrets.verifier);
    let fields: Vec<_> = (form.iter())
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let answer = match web.exchange(&sign_in.gateway, &fields).await {
        Ok(answer) => answer,
        Err(Refused::Grant(reason)) => bail!("the gateway refused the sign-in's code: {reason}"),
        Err(Refused::Failed(error)) => return Err(error.context("exchange the sign-in's code")),
    };
    let kept = Kept::answered(sign_in.gateway, answer, crate::clock::now());
    let mut stored = None;
    let keeping = async {
        stored = Some(keeper.keep(&kept).await);
    };
    keeper.exclusively(Box::pin(keeping)).await;
    stored.context("the keeper ran no keep")??;
    Ok(Device(Arc::new(Session::new(web, kept, keeper))))
}

/// Where the sign-in starts for `sign_in`, with `secrets`' challenge and
/// state.
fn authorize_url(sign_in: &SignIn, secrets: &Secrets) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_id", sign_in.client.as_str()),
            ("redirect_uri", sign_in.redirect.as_str()),
            ("response_type", "code"),
            ("code_challenge", &pkce_challenge(&secrets.verifier)),
            ("code_challenge_method", "S256"),
            ("state", &secrets.state),
            ("device_name", sign_in.name.as_str()),
        ])
        .finish();
    format!("{}?{query}", sign_in.gateway.join(paths::AUTHORIZE))
}

/// The code the sign-in returned with to `returned`, refused for another
/// address than `redirect`, another `state`, or OAuth's error.
fn code_of(redirect: &str, returned: &str, state: &str) -> Result<String> {
    let returned = url::Url::parse(returned)
        .with_context(|| format!("the sign-in returned to {returned}, which is no URL"))?;
    let redirect_url = url::Url::parse(redirect)
        .with_context(|| format!("the sign-in's redirect {redirect} is no URL"))?;
    ensure!(
        returned_to(&redirect_url, &returned),
        "the sign-in returned to {returned}, not {redirect}"
    );
    let query: HashMap<String, String> = returned.query_pairs().into_owned().collect();
    ensure!(
        query.get("state").map(String::as_str) == Some(state),
        "the sign-in returned with another state than it started with"
    );
    if let Some(error) = query.get("error") {
        let description = query.get("error_description").map_or("", String::as_str);
        bail!("the sign-in failed ({error}): {description}");
    }
    query
        .get("code")
        .cloned()
        .context("the sign-in returned without a code")
}

/// The parameters a sign-in's answer adds to the redirect's query.
const ANSWER_FIELDS: [&str; 4] = ["code", "state", "error", "error_description"];

/// Whether `returned` is `redirect` with a sign-in's answer added to its
/// query, which keeps the redirect's own parameters.
fn returned_to(redirect: &url::Url, returned: &url::Url) -> bool {
    let address = |url: &url::Url| {
        let mut address = url.clone();
        address.set_query(None);
        address.set_fragment(None);
        address
    };
    let own = |url: &url::Url| -> Vec<(String, String)> {
        (url.query_pairs().into_owned())
            .filter(|(name, _)| !ANSWER_FIELDS.contains(&name.as_str()))
            .collect()
    };
    address(redirect) == address(returned) && own(redirect) == own(returned)
}

/// The form that exchanges `code` for the device's tokens.
fn exchange_form(sign_in: &SignIn, code: &str, verifier: &str) -> [(&'static str, String); 5] {
    [
        ("grant_type", "authorization_code".to_owned()),
        ("code", code.to_owned()),
        ("code_verifier", verifier.to_owned()),
        ("redirect_uri", sign_in.redirect.clone()),
        ("client_id", sign_in.client.to_string()),
    ]
}

/// 32 random bytes as unpadded base64url text, a PKCE verifier's length.
fn random_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("draw random bytes: {error}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
mod tests;
