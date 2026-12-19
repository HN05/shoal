use shoal_forge_types::{
    conventions::labels::{
        Identified, LabelSource,
        change::{LabelEdit, NewLabel},
        uses::LabelUses,
    },
    numbers::LabelId,
};

use super::*;

fn bug() -> Identified {
    Identified {
        id: LabelId::new(4),
        label: Label {
            name: "type/bug".into(),
            description: String::new(),
            color: "#d73a4a".into(),
            exclusive: false,
            source: LabelSource::Repository,
        },
    }
}

fn deletion(open_issues: u64, open_prs: u64) -> DeletionPlan {
    DeletionPlan {
        label: bug(),
        uses: LabelUses {
            open_issues,
            open_prs,
        },
    }
}

fn renaming(to: &str) -> ProposedLabelChange {
    ProposedLabelChange::Edit {
        current: bug(),
        edit: LabelEdit {
            name: Some(to.into()),
            ..LabelEdit::default()
        },
    }
}

fn taken(name: &str) -> LabelRefusal {
    LabelRefusal::Taken {
        name: name.into(),
        existing: name.into(),
    }
}

#[test]
fn a_changed_label_or_a_proposed_name_taken_since_outdates_the_proposal() {
    let create = ProposedLabelChange::Create(NewLabel::named("area/quay"));
    let changed = LabelRefusal::Changed {
        name: "type/bug".into(),
    };
    assert!(outdates(&renaming("type/defect"), &changed));
    assert!(outdates(&create, &taken("area/quay")));
    assert!(outdates(&renaming("type/defect"), &taken("type/defect")));
}

#[test]
fn a_name_only_the_approver_chose_leaves_the_proposal_pending() {
    let create = ProposedLabelChange::Create(NewLabel::named("area/quay"));
    assert!(!outdates(&create, &taken("area/dock")));
    assert!(!outdates(
        &renaming("type/defect"),
        &LabelRefusal::BlankName
    ));
}

#[test]
fn a_deletion_whose_label_or_counts_changed_since_is_outdated() {
    let delete = ProposedLabelChange::Delete(deletion(3, 1));
    let outdated = LabelRefusal::PlanOutdated {
        name: "type/bug".into(),
    };
    let recounted = LabelRefusal::UsesChanged {
        name: "type/bug".into(),
        planned: deletion(3, 1).uses,
        current: deletion(2, 1).uses,
    };
    assert!(outdates(&delete, &outdated));
    assert!(outdates(&delete, &recounted));
    let uncounted = LabelRefusal::Uncounted {
        name: "type/bug".into(),
        reason: "the forge left out a total",
    };
    assert!(!outdates(&delete, &uncounted));
}

#[test]
fn an_approved_deletion_tells_the_agent_both_counts_and_the_closed_items() {
    let request: ApprovalRequest = serde_json::from_value(serde_json::json!({
        "space_number": 3, "item": 4, "space_id": "work", "target": "label",
        "name": "type/bug", "reason": "", "lifetime": "lease", "status": "pending",
        "created_at": 1, "active": true,
        "specification": {
            "repository": "https://forge.example/team/repo",
            "change": {"delete": deletion(3, 1)},
        },
    }))
    .unwrap();
    let message = approved_message(
        &request,
        &ProposalDecision::default(),
        &Made::Deleted(deletion(3, 1)),
    );
    assert!(
        message.contains("deleted label type/bug, which was on 3 open issues and 1 open PR"),
        "{message}"
    );
    assert!(
        message.contains("Closed issues and PRs lost it too"),
        "{message}"
    );
}
