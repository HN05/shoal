use shoal_forge_types::{
    conventions::labels::{
        Identified, LabelSource,
        change::{LabelEdit, NewLabel},
    },
    numbers::LabelId,
};

use super::*;

fn renaming(to: &str) -> ProposedLabelChange {
    ProposedLabelChange::Edit {
        current: Identified {
            id: LabelId::new(4),
            label: Label {
                name: "type/bug".into(),
                description: String::new(),
                color: "#d73a4a".into(),
                exclusive: false,
                source: LabelSource::Repository,
            },
        },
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
