use anyhow::Result;
use serde::Deserialize;
use shoal_protocol::{
    devices::RenewalToken,
    gateway::{TokenAnswer, WebUrl, paths},
};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::Web;

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use browser::Web;

/// Why the token endpoint gave no tokens.
#[derive(Debug)]
pub(crate) enum Refused {
    /// It does not accept the code or renewal token, as OAuth's
    /// `invalid_grant` says, with the gateway's account of why.
    Grant(String),
    /// It could not be reached, or answered otherwise.
    Failed(anyhow::Error),
}

/// OAuth's error answer.
#[derive(Deserialize)]
struct OAuthError {
    error: String,
    #[serde(default)]
    error_description: String,
}

impl Web {
    /// The next tokens of the device whose renewal token is `renewal`.
    pub(crate) async fn renew(
        &self,
        gateway: &WebUrl,
        renewal: &RenewalToken,
    ) -> Result<TokenAnswer, Refused> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", renewal.expose()),
        ];
        self.tokens(gateway, &form).await
    }

    /// A new device's tokens for the code a sign-in returned with.
    pub(crate) async fn exchange(
        &self,
        gateway: &WebUrl,
        form: &[(&str, &str)],
    ) -> Result<TokenAnswer, Refused> {
        self.tokens(gateway, form).await
    }

    async fn tokens(
        &self,
        gateway: &WebUrl,
        form: &[(&str, &str)],
    ) -> Result<TokenAnswer, Refused> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let url = gateway.join(paths::TOKEN);
        let (status, body) = (self.post_form(&url, body).await).map_err(Refused::Failed)?;
        answered(status, &body)
    }
}

/// The tokens the token endpoint answered with `status` and `body`.
fn answered(status: u16, body: &[u8]) -> Result<TokenAnswer, Refused> {
    if status == 200 {
        return serde_json::from_slice(body).map_err(|error| {
            Refused::Failed(anyhow::Error::new(error).context("the gateway sent invalid tokens"))
        });
    }
    match serde_json::from_slice::<OAuthError>(body) {
        Ok(refused) if refused.error == "invalid_grant" => {
            Err(Refused::Grant(refused.error_description))
        }
        Ok(refused) => Err(Refused::Failed(anyhow::anyhow!(
            "the gateway refused the tokens ({}): {}",
            refused.error,
            refused.error_description
        ))),
        Err(_) => Err(Refused::Failed(anyhow::anyhow!(
            "the gateway answered the token request with status {status}"
        ))),
    }
}

#[cfg(test)]
mod tests;
