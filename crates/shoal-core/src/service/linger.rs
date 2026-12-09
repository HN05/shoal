use super::{Platform, control::query};
use crate::tools::Tool;

pub async fn lingers() -> Option<bool> {
    let Platform::Linux = Platform::current().ok()? else {
        return None;
    };
    let user = rustix::process::geteuid().to_string();
    let shown = query(Tool::Loginctl, &["show-user", &user, "-p", "Linger"]).await;
    linger(&shown.ok()?)
}

fn linger(shown: &str) -> Option<bool> {
    match shown.trim().strip_prefix("Linger=")? {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
