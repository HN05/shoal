use proptest::prelude::*;
use shoal_core::test_support::properties;

use super::*;

const SPACE: Position = Position::of(&[Kind::Space]);
const BLOCKER: Position = Position::of(&[Kind::Space, Kind::Issue, Kind::Pr, Kind::Ci]);

/// The kinds a bare number names alone, which a post is not.
fn bare_kinds() -> Vec<Kind> {
    (Kind::ALL.into_iter())
        .filter(|kind| Selector::of(*kind, None, 1).is_some())
        .collect()
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn a_bare_number_names_the_one_kind_a_position_takes(
        kind in proptest::sample::select(bare_kinds()),
        number in 0u64..100_000,
    ) {
        let position = Position::of(std::slice::from_ref(Kind::ALL.iter().find(|k| **k == kind).unwrap()));
        let bare = position.parse(&number.to_string()).unwrap();
        let prefixed = format!("{}{number}", kind.prefix());
        prop_assert_eq!(position.parse(&prefixed), Ok(bare));
    }

    #[test]
    fn a_selector_of_a_kind_that_fits_is_taken(
        selector in crate::selectors::tests::selector(),
    ) {
        let position = Position::of(&Kind::ALL);
        prop_assert_eq!(position.parse(&selector.to_string()), Ok(selector));
    }
}

#[test]
fn a_bare_number_where_several_kinds_fit_is_refused_naming_each_form() {
    let refusal = BLOCKER.parse("12").unwrap_err();
    assert!(matches!(&refusal, Refusal::NoKind { kinds, .. } if kinds == BLOCKER.kinds()));
    let message = refusal.to_string();
    assert!(message.contains("s12, i12, pr12 or ci12"), "{message}");
}

#[test]
fn a_selector_of_another_kind_is_refused_naming_the_right_form() {
    let refusal = SPACE.parse("pr12").unwrap_err();
    assert_eq!(
        refusal,
        Refusal::Kind {
            text: "pr12".into(),
            given: Kind::Pr,
            number: 12,
            kinds: vec![Kind::Space],
        }
    );
    let message = refusal.to_string();
    assert!(message.contains("say s12"), "{message}");
}

#[test]
fn an_owned_item_keeps_its_owner_where_it_fits() {
    let position = Position::of(&[Kind::Thread]);
    assert_eq!(position.parse("s3/t2").unwrap().to_string(), "s3/t2");
    assert_eq!(position.parse("2").unwrap().to_string(), "t2");
}

#[test]
fn a_set_of_a_kind_that_fits_is_taken() {
    let query = SPACE.parse_query("i42/s:-done").unwrap();
    assert_eq!(query.to_string(), "i42/s:-done");
    assert_eq!(
        SPACE.parse_query("12"),
        Ok(Query::One(SPACE.parse("12").unwrap()))
    );
}

#[test]
fn a_set_of_another_kind_is_refused() {
    let refusal = SPACE.parse_query("m1/pr").unwrap_err();
    assert!(
        matches!(
            refusal,
            Refusal::SetKind {
                given: Kind::Pr,
                ..
            }
        ),
        "{refusal}"
    );
}

#[test]
fn the_current_entity_of_a_kind_that_fits_is_taken() {
    assert_eq!(SPACE.parse_current("s."), Some(Ok(Current::Space)));
    assert_eq!(SPACE.parse_current(".."), Some(Ok(Current::Parent)));
    assert_eq!(SPACE.parse_current("."), Some(Ok(Current::Innermost)));
    assert_eq!(SPACE.parse_current("s12"), None);
}

#[test]
fn a_current_entity_of_no_kind_that_fits_is_refused_naming_those_that_do() {
    let refusal = SPACE.parse_current("r.").unwrap().unwrap_err();
    let message = refusal.to_string();
    assert!(message.contains("say s."), "{message}");
    let threads = Position::of(&[Kind::Thread]);
    let refusal = threads.parse_current(".").unwrap().unwrap_err();
    assert!(matches!(refusal, Refusal::CurrentKind { .. }), "{refusal}");
}

#[test]
fn this_machine_where_it_does_not_fit_is_refused_as_a_current_entity() {
    let message = SPACE.parse("m.").unwrap_err().to_string();
    assert!(message.contains("say s."), "{message}");
}

#[test]
fn a_bare_number_where_only_posts_fit_names_what_a_post_follows() {
    let refusal = Position::of(&[Kind::Post]).parse("3").unwrap_err();
    assert!(matches!(refusal, Refusal::Within { .. }), "{refusal}");
}
