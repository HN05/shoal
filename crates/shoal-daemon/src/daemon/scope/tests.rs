use shoal_protocol::space_names::SpaceSelector;

use super::{Access, Caller, Need, Reading, Refused, authorize, refused};
use crate::config::permissions::{Acting, PermissionsConfig};
use crate::daemon::test_support::{chat, given_chat, manager, repository};
use crate::protocol::{SpaceMethod, WorkspaceMethod};

#[test]
fn a_request_goes_on_where_its_caller_answers_yes() {
    for need in [
        Need::Control,
        Need::ReadControlled(Reading::Only),
        Need::Read(Reading::Only),
    ] {
        assert_eq!(refused(need, true, false), None);
    }
}

#[test]
fn a_reader_reads_the_space_whose_worktree_it_reads_and_changes_nothing_there() {
    assert_eq!(refused(Need::Read(Reading::Only), false, true), None);
    assert_eq!(
        refused(Need::ReadControlled(Reading::Only), false, true),
        None
    );
    assert_eq!(refused(Need::Control, false, true), Some(Refused::Reader));
}

#[test]
fn a_request_is_refused_outside_what_its_caller_answers_yes_for() {
    for need in [
        Need::Control,
        Need::ReadControlled(Reading::Only),
        Need::Read(Reading::Only),
    ] {
        assert_eq!(refused(need, false, false), Some(Refused::Outside));
    }
}

/// A space's process looks up the status of a space outside its subtree as
/// its `read_any_space` permission lets it, and renames none there.
#[tokio::test]
async fn a_scope_reads_a_space_outside_its_subtree_as_read_any_space_allows() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let reading = chat(&manager, "reading", "chat", Some(&repo), None).await;
    let given = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        ..PermissionsConfig::default()
    };
    let narrow = given_chat(&manager, "narrow", "chat", Some(&repo), None, given).await;
    let executions = manager.agents.executions();
    for (token, space) in [("reading", &reading.id), ("narrow", &narrow.id)] {
        let caller = Caller {
            space_id: space.clone(),
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        };
        executions.issue_scope(token.into(), caller).await;
    }
    let target = || SpaceSelector::id(&top.id);
    let allowed = async |token: &str, mut method: crate::protocol::Operation| {
        authorize(&manager, Some(&token.into()), &mut method)
            .await
            .is_ok()
    };
    let status = || SpaceMethod::SpaceStatus { space: target() }.into();
    let inspect = || {
        WorkspaceMethod::InspectWorkspace {
            workspace: target(),
        }
        .into()
    };
    let rename = || {
        let name = "renamed".parse().unwrap();
        SpaceMethod::SetSpace {
            space: target(),
            change: shoal_protocol::protocol::SpaceChange::name(name),
        }
        .into()
    };
    assert!(allowed("reading", status()).await);
    assert!(allowed("reading", inspect()).await);
    assert!(!allowed("reading", rename()).await);
    assert!(!allowed("narrow", status()).await);
    assert!(!allowed("narrow", inspect()).await);
}
