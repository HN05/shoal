//! How each forge's tokens sign in.
use crate::backends::{ForgeKind, dispatch};

/// How a forge's tokens sign in, to its API and to Git over HTTPS.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub trait SignIn {
    /// Whether a token signs in together with the email of the account it
    /// belongs to.
    fn uses_account_email(&self) -> bool {
        false
    }

    /// The Authorization header value that signs a request in with
    /// `token`, which belongs to `email` where the forge needs it.
    fn authorization(&self, token: &str, _email: Option<&str>) -> String {
        format!("Bearer {token}")
    }

    /// The username Git sends over HTTPS with a token as the password.
    fn git_username(&self) -> &'static str;
}
