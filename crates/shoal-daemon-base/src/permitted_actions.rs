use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::approvals::Reached;
use shoal_protocol::config::permissions::PermissionKey;

#[derive(Clone)]
pub struct Action {
    pub key: PermissionKey,
    pub action: String,
    pub repository: Option<RepositoryId>,
    pub reached: Option<Reached>,
    pub detail: Option<String>,
}

impl Action {
    pub fn new(key: PermissionKey, action: impl Into<String>) -> Self {
        Self {
            key,
            action: action.into(),
            repository: None,
            reached: None,
            detail: None,
        }
    }

    pub fn with_detail(self, detail: String) -> Self {
        Self {
            detail: Some(detail),
            ..self
        }
    }

    pub fn in_repository(self, repository: RepositoryId) -> Self {
        Self {
            repository: Some(repository),
            ..self
        }
    }

    pub fn request(
        key: PermissionKey,
        request: &impl serde::Serialize,
        repository: Option<RepositoryId>,
    ) -> Self {
        Self {
            key,
            action: request_text(request),
            repository,
            reached: None,
            detail: None,
        }
    }
}

const NAMED_WHOLE: usize = 160;

/// A long request shows its start and a digest of all of it, so that another
/// request is another action.
fn request_text(request: &impl serde::Serialize) -> String {
    use sha2::{Digest, Sha256};
    let text = serde_json::to_string(request).unwrap_or_default();
    if text.len() <= NAMED_WHOLE {
        return text;
    }
    let shown = (text.char_indices())
        .take_while(|(at, _)| *at < NAMED_WHOLE)
        .map(|(_, c)| c)
        .collect::<String>();
    let digest = hex::encode(&Sha256::digest(text.as_bytes())[..8]);
    format!("{shown}… (sha256 {digest})")
}

#[cfg(test)]
mod tests;
