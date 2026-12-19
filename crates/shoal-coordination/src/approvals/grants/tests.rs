use std::sync::{Arc, Mutex};

use anyhow::{Result, ensure};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::approvals::SecretSpecification;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::hub::Member;
use shoal_protocol::protocol::Body;

use super::*;
use crate::approvals::{ApprovalRequestExt, Specification, Target};
use crate::daemon::Relay;
use crate::stand_in::{Fixture, gate::Ungated, hub::Far};

/// The other machines, which answer a listing of the space `far`'s
/// approval requests with `listed`.
struct Listing {
    far: SpaceId,
    listed: Arc<Mutex<Vec<ApprovalRequest>>>,
}

impl Relay for Listing {
    fn action_decision_elsewhere(
        &self,
        proposal: ActionProposal,
    ) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision_elsewhere(proposal)
    }

    fn message_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: crate::notifications::AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.message_elsewhere(id, kind, message)
    }

    fn ask_machine<'a>(
        &'a self,
        _: &'a Member,
        operation: Operation,
        _: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        let listing = Operation::Approval(ApprovalMethod::ListApprovals {
            space: Some(SpaceSelector::id(&self.far)),
        });
        let asked = serde_json::to_value(&operation).unwrap();
        let listed = self.listed.lock().unwrap().clone();
        Box::pin(async move {
            ensure!(asked == serde_json::to_value(&listing)?, "asked {asked}");
            Ok(Body::ApprovalRequests(listed))
        })
    }

    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Absent.ask_machine_or_hold(machine, operation, caller)
    }

    fn pass_up<'a>(
        &'a self,
        above: SpaceId,
        event: crate::daemon::PassedUp<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.pass_up(above, event)
    }

    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a shoal_ids::member_ids::MemberId,
        marks: shoal_protocol::hub::alerts::AlertMarks,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.mark_alerts_elsewhere(machine, marks)
    }

    fn ask_member<'a>(
        &'a self,
        machine: &'a shoal_ids::member_ids::MemberId,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Absent.ask_member(machine, operation, caller)
    }
}

/// The space `space`'s request for the secret `name`, kept for the
/// workspace's lifetime.
fn secret(space: &SpaceId, name: &str) -> ApprovalRequest {
    ApprovalRequest::new(
        space,
        Target::Secret(name.into()),
        "default",
        Specification::Secret(SecretSpecification {
            value: shoal_protocol::config::value::Value::Cmd {
                cmd: vec!["token-source".into()],
                on: None,
            },
            tools: Vec::new(),
        }),
        Lifetime::Workspace,
        Some("Publish the package"),
    )
}

fn approved(mut request: ApprovalRequest) -> ApprovalRequest {
    request.status = DecisionStatus::Approved;
    request
}

#[tokio::test]
async fn a_coordinator_elsewhere_approves_under_a_grant_its_machine_lists() {
    let far = SpaceId::from("far");
    let listed = Arc::new(Mutex::new(Vec::new()));
    let (hub, relay) = (
        Far {
            far: far.clone(),
            permissions: Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS),
        },
        Listing {
            far: far.clone(),
            listed: listed.clone(),
        },
    );
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
            daemon.relay = Box::new(relay);
        })
        .await,
    );
    fixture.run_elsewhere(&far, "other");
    let child = fixture.workspace("child", None).await;
    let requested = (fixture.coordination)
        .request_approval(secret(&child.id, "token"))
        .await
        .unwrap()
        .unwrap();
    let (key, decider) = (requested.key.clone(), far.clone());
    (fixture.store())
        .write(move |tx| super::super::routing::route(tx, &key, &decider, None).map(drop))
        .await
        .unwrap();
    let coordinator = Caller::of_space(far.clone());
    let approve = || {
        (fixture.coordination).decide_routed_approval(
            &**fixture,
            &coordinator,
            requested.number,
            true,
            None,
            Default::default(),
        )
    };
    // Neither a grant of another secret nor one that a space below `far`
    // holds lets `far` approve it.
    let other_space = approved(secret(&SpaceId::from("sibling"), "token"));
    for listing in [
        Vec::new(),
        vec![approved(secret(&far, "other")), other_space],
    ] {
        *listed.lock().unwrap() = listing;
        let refused = approve().await.unwrap_err();
        assert!(
            format!("{refused:#}").contains("holds no grant"),
            "{refused:#}"
        );
    }
    *listed.lock().unwrap() = vec![approved(secret(&far, "token"))];
    assert_eq!(approve().await.unwrap().status, DecisionStatus::Approved);
}
