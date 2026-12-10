use super::*;

fn filters(text: &str) -> Filters {
    Filters::parse(text, Kind::Pr, text).unwrap()
}

#[test]
fn every_clause_must_hold_and_any_term_of_one() {
    let failing_or_pending_not_draft = filters("failing,pending:-draft");
    let member = |holding: &'static [Filter]| move |filter| holding.contains(&filter);
    assert!(failing_or_pending_not_draft.keeps(member(&[Filter::Failing, Filter::Open])));
    assert!(failing_or_pending_not_draft.keeps(member(&[Filter::Pending])));
    assert!(!failing_or_pending_not_draft.keeps(member(&[Filter::Failing, Filter::Draft])));
    assert!(!failing_or_pending_not_draft.keeps(member(&[Filter::Passing])));
}

#[test]
fn a_filter_the_kind_lacks_is_refused_naming_those_it_takes() {
    let refusal = Filters::parse("m1/s:failing", Kind::Space, "failing").unwrap_err();
    assert!(
        matches!(&refusal, Refusal::Filter { name, kind: Kind::Space, .. } if name == "failing")
    );
    let message = refusal.to_string();
    assert!(message.contains(":working, :waiting"), "{message}");
}

#[test]
fn filters_print_as_they_parse() {
    assert_eq!(
        filters("failing,pending:-draft").to_string(),
        ":failing,pending:-draft"
    );
}

#[test]
fn a_filter_is_required_where_a_clause_holds_only_with_it() {
    assert!(filters("open:failing,pending").requires(Filter::Open));
    assert!(!filters("open,merged").requires(Filter::Open));
    assert!(!filters("-open").requires(Filter::Open));
    assert!(!filters("failing").requires(Filter::Open));
}
