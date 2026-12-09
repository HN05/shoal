use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use shoal_protocol::triggers::WebhookRequest;

use super::Signature;

impl Signature {
    pub(crate) fn header(&self) -> &str {
        match self {
            Self::Forgejo => "x-forgejo-signature",
            Self::Github => "x-hub-signature-256",
            Self::Header(header) => header,
        }
    }

    pub fn verifies(&self, secret: &[u8], request: &WebhookRequest, body: &[u8]) -> bool {
        let Some(value) = request.header(self.header()) else {
            return false;
        };
        let digits = match self {
            Self::Github => value.strip_prefix("sha256="),
            Self::Header(_) => Some(value.strip_prefix("sha256=").unwrap_or(value)),
            Self::Forgejo => Some(value),
        };
        let Some(signature) = digits.and_then(|digits| hex::decode(digits.trim()).ok()) else {
            return false;
        };
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
            return false;
        };
        mac.update(body);
        // Compares in constant time, so the time taken tells nothing of
        // the expected signature.
        mac.verify_slice(&signature).is_ok()
    }
}

#[cfg(test)]
mod tests;
