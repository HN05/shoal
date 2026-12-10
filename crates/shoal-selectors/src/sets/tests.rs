use proptest::prelude::*;
use shoal_core::test_support::properties;
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;

use super::*;
use crate::{Filter, Term};

/// A set one step from an entity, or of a kind alone, with filters its kind
/// takes.
fn set() -> impl Strategy<Value = Set> {
    let relation = proptest::sample::select(Relation::ALL.to_vec());
    (relation, crate::selectors::tests::selector(), any::<bool>()).prop_flat_map(
        |(relation, selector, alone)| {
            let (from, kind) = relation.step();
            let from = Selector::of(from, None, selector.number()).filter(|_| !alone);
            let filters = match kind.filters() {
                [] => Just(None).boxed(),
                taken => proptest::option::of(filters(taken)).boxed(),
            };
            filters.prop_map(move |filters| Set {
                from,
                kind,
                filters,
            })
        },
    )
}

fn filters(taken: &'static [Filter]) -> impl Strategy<Value = Filters> {
    let term = (proptest::sample::select(taken), any::<bool>())
        .prop_map(|(filter, negated)| Term { filter, negated });
    proptest::collection::vec(proptest::collection::vec(term, 1..3), 1..3)
        .prop_map(|clauses| Filters { clauses })
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn a_printed_set_parses_back(set in set()) {
        let query = Query::Set(set);
        prop_assert_eq!(query.to_string().parse::<Query>(), Ok(query));
    }

    #[test]
    fn a_selector_of_one_entity_is_one(selector in crate::selectors::tests::selector()) {
        prop_assert_eq!(selector.to_string().parse::<Query>(), Ok(Query::One(selector)));
    }
}

#[test]
fn a_kind_without_a_number_is_the_set_one_step_away() {
    let Ok(Query::Set(set)) = "m1/s".parse() else {
        panic!("m1/s is a set");
    };
    assert_eq!(set.from(), Some(Selector::Machine(MemberNumber::new(1))));
    assert_eq!(set.kind(), Kind::Space);
    assert_eq!(set.relation(), Some(Relation::MachineSpaces));
}

#[test]
fn a_relations_default_filter_yields_to_an_explicit_one() {
    let filters = |text: &str| match text.parse() {
        Ok(Query::Set(set)) => set.filters().map(|filters| filters.to_string()),
        other => panic!("{text} is no set: {other:?}"),
    };
    assert_eq!(filters("r12/pr").as_deref(), Some(":open"));
    assert_eq!(filters("r12/pr:merged").as_deref(), Some(":merged"));
    assert_eq!(filters("r12/ci").as_deref(), Some(":queued,running"));
    assert_eq!(filters("m1/s"), None);
}

#[test]
fn a_kind_alone_takes_its_entities_from_the_context() {
    let Ok(Query::Set(set)) = "pr:failing".parse() else {
        panic!("pr:failing is a set");
    };
    assert_eq!((set.from(), set.kind()), (None, Kind::Pr));
    assert_eq!(set.relation(), None);
}

#[test]
fn a_step_no_relation_takes_is_refused_naming_those_that_lead_on() {
    let refusal = "t5/pr".parse::<Query>().unwrap_err();
    assert!(matches!(
        refusal,
        Refusal::Step {
            from: Kind::Thread,
            to: Kind::Pr,
            ..
        }
    ));
    let message = refusal.to_string();
    assert!(message.contains("/s or /a"), "{message}");
}

#[test]
fn a_chain_of_steps_is_refused() {
    let refusal = "m1/s/pr".parse::<Query>().unwrap_err();
    assert_eq!(refusal, Refusal::Chain("m1/s/pr".into()));
}

#[test]
fn an_owned_item_steps_on_after_its_owner() {
    let Ok(Query::Set(set)) = "r12/pr42/s".parse() else {
        panic!("r12/pr42/s is a set");
    };
    assert_eq!(set.relation(), Some(Relation::PrSpaces));
    assert_eq!(set.to_string(), "r12/pr42/s");
}

#[test]
fn a_filter_after_one_entity_is_refused() {
    let refusal = "r12/pr42:open".parse::<Query>().unwrap_err();
    assert_eq!(refusal, Refusal::FilteredOne("r12/pr42:open".into()));
}

#[test]
fn a_spelt_out_kind_is_answered_with_its_prefix() {
    let refusal = "r12/space:-done".parse::<Query>().unwrap_err();
    let right = "r12/s:-done".to_owned();
    assert!(
        matches!(refusal, Refusal::Spelling { right: ref given, .. } if *given == right),
        "{refusal}"
    );
}

#[test]
fn an_owned_item_stays_one_entity() {
    let item = crate::RepositoryItem {
        repository: Some(RepositoryNumber::new(12)),
        number: 42,
    };
    assert_eq!("r12/pr42".parse(), Ok(Query::One(Selector::Pr(item))));
}
