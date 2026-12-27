use shoal_protocol::{approvals::action::ApprovalUse, config::permissions::PermissionKey};

use super::*;
use crate::{
    directory,
    identity::{Identity, KeyPair},
    members,
    stand_in::{self, StandIn},
    test_support::answering,
};

#[tokio::test]
async fn only_the_connected_claimant_can_answer_before_the_requesters_first_report() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let daemon = StandIn::default();
    let proposal = ActionProposal {
        requester: SpaceId::generate(),
        key: PermissionKey::SkipQueue,
        usage: ApprovalUse::Take,
        specification: ActionSpecification {
            action: "start the agent now".into(),
            repository: None,
            space: None,
            worktree: None,
            detail: Some("inspection finished".into()),
        },
    };
    let ask = || hub.route_action_approval(&daemon, proposal.clone(), None);
    let missing = ask().await.unwrap_err().to_string();
    assert!(missing.contains(proposal.requester.as_str()), "{missing}");

    let id = proposal.requester.clone();
    let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
    let laptop = hub
        .store
        .write(move |tx| {
            let member = members::join(tx, "laptop", &key)?;
            directory::claim_space(tx, &member, &id)?;
            Ok(member)
        })
        .await
        .unwrap();
    let offline = ask().await.unwrap_err().to_string();
    assert!(offline.contains("offline"), "{offline}");

    let expected = proposal.specification.clone();
    let link = answering(move |call| match call {
        Call::ActionApproval {
            proposal,
            origin: None,
        } if proposal.specification == expected && proposal.usage == ApprovalUse::Take => {
            Reply::ActionDecision(ActionDecision::Approved)
        }
        _ => Reply::Left,
    });
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    let reply = ask().await.unwrap();
    assert!(
        matches!(reply, Reply::ActionDecision(ActionDecision::Approved)),
        "{reply:?}"
    );
}

#[test]
fn an_unregistered_repository_still_binds_the_approval() {
    let mut specification = ActionSpecification {
        action: "start the agent now".into(),
        repository: Some(RepositoryId::from("away".to_owned())),
        space: None,
        worktree: None,
        detail: Some("inspection finished".into()),
    };
    localize_repository(&mut specification, None);
    assert_eq!(specification.repository, None);
    let detail = specification.detail.unwrap();
    assert!(detail.contains("away"), "{detail}");
    assert!(detail.contains("inspection finished"), "{detail}");
}
