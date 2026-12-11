//! Callers that read a workspace outside their subtree but control none of
//! it, as tests of the read question send requests from them.
use crate::config::permissions::{Acting, PermissionsConfig};
use crate::daemon::{
    Manager,
    scope::{Access, Caller, authorize},
};
use crate::model::Workspace;
use crate::protocol::Operation;
use std::sync::Arc;

/// The scope token of a chat beside the workspace, which reads every space
/// as its mode's `read_any_space` lets it, and controls none outside its
/// own subtree.
pub(crate) const READING: &str = "reading";
/// The scope token of a chat beside the workspace whose `read_any_space`
/// is `deny`.
pub(crate) const NARROW: &str = "narrow";

/// A top-level workspace, with the chats beside it whose processes hold
/// the scope tokens [`READING`] and [`NARROW`].
pub(crate) async fn workspace_beside_readers(
    manager: &Arc<Manager>,
    root: &std::path::Path,
) -> Workspace {
    let checkout = super::repository(root, "repo");
    let repository = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager.create_workspace(&repository.id, "top".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let reading = super::chat(manager, READING, "chat", Some(&repository), None).await;
    let narrow = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        ..PermissionsConfig::default()
    };
    let narrow = super::given_chat(manager, NARROW, "chat", Some(&repository), None, narrow);
    let narrow = narrow.await;
    for (token, space) in [(READING, reading.id), (NARROW, narrow.id)] {
        let caller = Caller {
            space_id: space,
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        };
        manager
            .agents
            .executions()
            .issue_scope(token.into(), caller)
            .await;
    }
    workspace
}

/// Whether the process holding `token` may send `method`.
pub(crate) async fn allowed(manager: &Manager, token: &str, method: impl Into<Operation>) -> bool {
    refusal(manager, token, method).await.is_none()
}

/// Why the process holding `token` may not send `method`, none where it may.
pub(crate) async fn refusal(
    manager: &Manager,
    token: &str,
    method: impl Into<Operation>,
) -> Option<String> {
    let mut method = method.into();
    let authorized = authorize(manager, Some(&token.into()), &mut method).await;
    authorized.err().map(|error| format!("{error:#}"))
}
