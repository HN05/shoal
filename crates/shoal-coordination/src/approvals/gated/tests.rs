use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;

use super::super::{ApprovalRequestExt, HoldSpecification, Specification, Target};
use super::*;

fn at(gate: Option<GateStep>, operation: Option<&str>) -> ApprovalRequest {
    let mut request = ApprovalRequest::new(
        &SpaceId::from("owner"),
        Target::Hold("review".into()),
        "review",
        Specification::Hold(HoldSpecification {
            hold: "review".into(),
        }),
        Lifetime::Workspace,
        None,
    );
    request.gate = gate;
    request.operation = operation.map(Into::into);
    request
}

#[test]
fn only_an_allowed_request_without_an_operation_is_stranded() {
    assert!(is_stranded(&at(Some(GateStep::Allowed), None)));
    assert!(!is_stranded(&at(Some(GateStep::Allowed), Some("push"))));
    assert!(!is_stranded(&at(Some(GateStep::Deciding), None)));
    assert!(!is_stranded(&at(None, None)));
}
