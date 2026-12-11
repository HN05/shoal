use super::*;

#[test]
fn each_current_form_reads_back_as_it_prints() {
    for current in [
        Current::Innermost,
        Current::Parent,
        Current::Space,
        Current::Repository,
        Current::Machine,
        Current::Pr,
    ] {
        assert_eq!(Current::parse(&current.to_string()), Some(Ok(current)));
    }
}

#[test]
fn text_without_a_trailing_dot_names_no_current_entity() {
    assert_eq!(Current::parse("s12"), None);
    assert_eq!(Current::parse("r12/pr4"), None);
    assert_eq!(Current::parse(""), None);
}

#[test]
fn a_kind_without_a_current_entity_is_refused() {
    let refusal = Current::parse("i.").unwrap().unwrap_err();
    assert!(matches!(
        refusal,
        Refusal::NoCurrent {
            kind: Kind::Issue,
            ..
        }
    ));
    let message = refusal.to_string();
    assert!(message.contains("i1"), "{message}");
}

#[test]
fn a_kind_spelt_out_is_refused_naming_its_prefix() {
    let refusal = Current::parse("space.").unwrap().unwrap_err();
    assert_eq!(
        refusal,
        Refusal::Spelling {
            text: "space.".into(),
            right: "s.".into()
        }
    );
}

#[test]
fn other_text_before_the_dot_is_refused() {
    assert!(matches!(
        Current::parse("s1."),
        Some(Err(Refusal::Malformed(_)))
    ));
    assert!(matches!(
        Current::parse("x."),
        Some(Err(Refusal::Prefix { .. }))
    ));
    assert!(matches!(
        Current::parse("..."),
        Some(Err(Refusal::Malformed(_)))
    ));
}

#[test]
fn each_kind_with_a_current_entity_names_it() {
    for kind in Kind::ALL {
        if let Some(current) = Current::of_kind(kind) {
            assert_eq!(current.kind(), Some(kind));
        }
    }
    assert_eq!(Current::Innermost.kind(), None);
    assert_eq!(Current::Parent.kind(), Some(Kind::Space));
}
