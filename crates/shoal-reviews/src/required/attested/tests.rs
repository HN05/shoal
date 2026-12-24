use shoal_ids::space_ids::SpaceId;

use super::{Attested, Inputs};
use crate::{config::repo::ReviewUnit, required::Gate};

fn inputs(head: &str) -> Inputs {
    Inputs {
        head: head.into(),
        base: "b0".into(),
        unit: ReviewUnit::default(),
        reviews: Vec::new(),
    }
}

#[test]
fn an_outcome_is_recalled_only_for_the_same_inputs_gate_and_workspace() {
    let attested = Attested::default();
    let workspace = SpaceId::from("w1");
    let refusal = Some("merging waits for a review".to_owned());
    attested.remember(
        workspace.clone(),
        Gate::Merge,
        inputs("h1"),
        refusal.clone(),
    );

    assert_eq!(
        attested.recall(&workspace, Gate::Merge, &inputs("h1")),
        Some(refusal)
    );
    assert_eq!(
        attested.recall(&workspace, Gate::Merge, &inputs("h2")),
        None
    );
    assert_eq!(attested.recall(&workspace, Gate::Pr, &inputs("h1")), None);
    let other = SpaceId::from("w2");
    assert_eq!(attested.recall(&other, Gate::Merge, &inputs("h1")), None);
}

#[test]
fn a_new_outcome_replaces_the_workspaces_last() {
    let attested = Attested::default();
    let workspace = SpaceId::from("w1");
    attested.remember(workspace.clone(), Gate::Merge, inputs("h1"), None);
    attested.remember(workspace.clone(), Gate::Merge, inputs("h2"), None);

    assert_eq!(
        attested.recall(&workspace, Gate::Merge, &inputs("h1")),
        None
    );
    assert_eq!(
        attested.recall(&workspace, Gate::Merge, &inputs("h2")),
        Some(None)
    );
}
