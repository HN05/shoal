use crate::backends::{ForgeKind, dispatch};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub trait SignIn {
    fn uses_account_email(&self) -> bool {
        false
    }

    fn authorization(&self, token: &str, _email: Option<&str>) -> String {
        format!("Bearer {token}")
    }

    fn git_username(&self) -> &'static str;
}
