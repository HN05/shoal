use super::{ApprovalRequest, DecisionStatus, GateStep};

pub trait RequestText {
    fn notification(&self) -> String;

    fn withdrawal_notification(&self) -> String;

    fn routed_message(&self) -> String;

    fn decision_message(&self) -> String;
}

impl RequestText for ApprovalRequest {
    fn notification(&self) -> String {
        format!(
            "approval {}: {}{}{}; approve with shoal approvals --approve {}",
            self.number.approval(),
            self.subject(),
            reason_suffix(self),
            gate_suffix(self),
            self.number.approval()
        )
    }

    fn withdrawal_notification(&self) -> String {
        format!(
            "approval {}: {} was withdrawn; no decision needed",
            self.number.approval(),
            self.subject()
        )
    }

    fn routed_message(&self) -> String {
        format!(
            "{}: approval {id}: {}: {}{}; decide with shoal approvals --approve {id} or shoal approvals --deny {id}, or pass it up with shoal approvals --escalate {id}",
            self.space_name(),
            self.subject(),
            self.reason,
            gate_suffix(self),
            id = self.number.approval()
        )
    }

    fn decision_message(&self) -> String {
        let next = match self.status {
            DecisionStatus::Approved => "retry the command that requested it",
            _ => "do not retry it",
        };
        format!(
            "Approval {} for {} was {}: {next}.",
            self.number.approval(),
            self.subject(),
            self.status
        )
    }
}

fn reason_suffix(request: &ApprovalRequest) -> String {
    match request.reason.as_str() {
        "" => String::new(),
        reason => format!(": {reason}"),
    }
}

fn gate_suffix(request: &ApprovalRequest) -> String {
    match &request.gate {
        Some(GateStep::Escalated { reason, rule }) => {
            format!(" (the gate passed it on: {reason}; case: {rule})")
        }
        Some(GateStep::Unapplied { error }) => format!(" (the gate allowed it, then: {error})"),
        Some(GateStep::Unjudged { reason }) => format!(" (the gate did not judge it: {reason})"),
        _ => String::new(),
    }
}
