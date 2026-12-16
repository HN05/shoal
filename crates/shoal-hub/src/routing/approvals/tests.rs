use shoal_protocol::{
    approvals::{ActionSpecification, action::ApprovalUse},
    config::permissions::PermissionKey,
};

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
        key: PermissionKey::UserHolds,
        usage: ApprovalUse::Take,
        specification: ActionSpecification {
            action: "release the hold".into(),
            repository: None,
            space: None,
            worktree: None,
            detail: Some("inspection finished".into()),
        },
    };
    let ask = || hub.route_action_approval(&daemon, proposal.clone());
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
        Call::ActionApproval { proposal }
            if proposal.specification == expected && proposal.usage == ApprovalUse::Take =>
        {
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
