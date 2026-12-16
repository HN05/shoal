use super::*;
use crate::{Kind, Reader};
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

fn selectors(text: &str) -> Vec<String> {
    let written = references(text).unwrap();
    written
        .into_iter()
        .map(|written| written.selector)
        .collect()
}

#[test]
fn each_bracketed_selector_is_a_reference_once() {
    let text = "See [[t5]] and [[r12/pr42]], then [[t5]] again.";
    assert_eq!(selectors(text), ["t5", "r12/pr42"]);
}

#[test]
fn sets_and_current_entities_are_references() {
    let written = references("[[m1/s:-done]] beside [[pr.]] and [[.]]").unwrap();
    let referents: Vec<&Referent> = written.iter().map(|written| &written.referent).collect();
    assert!(
        matches!(referents[0], Referent::Query(Query::Set(set)) if set.kind() == Kind::Space),
        "{referents:?}"
    );
    assert_eq!(referents[1], &Referent::Current(Current::Pr));
    assert_eq!(referents[2], &Referent::Current(Current::Innermost));
}

#[test]
fn bare_and_spaced_text_is_no_reference() {
    assert_eq!(
        selectors("t5, [t5], [[ t5 ]], [[]], [[a b]] and [[t5"),
        Vec::<String>::new()
    );
}

#[test]
fn references_in_markdown_code_are_text() {
    let text =
        "Write `[[t5]]` or\n```\n[[pr42]]\n```\nbut [[i7]] counts, as does `` a ` [[s3]] ``x[[s4]]";
    assert_eq!(selectors(text), ["i7", "s4"]);
}

#[test]
fn references_in_tilde_fenced_and_indented_code_are_text() {
    let text = "Run\n\n~~~\nshoal view [[pr42]]\n~~~\n\nor\n\n    shoal view [[t5]]\n\nfor [[i7]].";
    assert_eq!(selectors(text), ["i7"]);
}

#[test]
fn a_list_items_continuation_is_no_code() {
    assert_eq!(selectors("- Fix:\n\n    see [[pr42]]"), ["pr42"]);
}

#[test]
fn an_unclosed_backtick_leaves_the_rest_readable() {
    assert_eq!(selectors("a ` then [[s3]]"), ["s3"]);
}

#[test]
fn a_reference_that_names_nothing_is_refused() {
    let refusal = references("Fixed in [[space12]]").unwrap_err();
    assert!(matches!(refusal, Refusal::Spelling { .. }), "{refusal:?}");
}

#[test]
fn spans_cover_the_brackets() {
    let text = "é [[s3]]!";
    let spans: Vec<_> = reference_spans(text).collect();
    assert_eq!(spans, [(3..9, "s3")]);
    assert_eq!(&text[spans[0].0.clone()], "[[s3]]");
}

#[test]
fn a_query_reads_in_its_readers_numbering_and_back() {
    let reader = Reader {
        repository: Some(RepositoryNumber::new(12)),
        space: Some(SpaceNumber::new(3)),
    };
    let set = Query::parse("i42/s").unwrap();
    let whole = set.whole_for(&reader);
    assert_eq!(whole.to_string(), "r12/i42/s");
    assert_eq!(whole.read_by(&reader), set);
    assert_eq!(
        Query::parse("t2").unwrap().whole_for(&reader).to_string(),
        "s3/t2"
    );
}

#[test]
fn a_set_without_an_owner_takes_its_writers_and_reads_without_it() {
    let writer = Reader {
        repository: Some(RepositoryNumber::new(12)),
        space: Some(SpaceNumber::new(3)),
    };
    let elsewhere = Reader {
        repository: Some(RepositoryNumber::new(7)),
        space: Some(SpaceNumber::new(5)),
    };
    for (written, whole) in [
        ("pr:open", "r12/pr:open"),
        ("pr:failing/ci", "r12/pr:failing/ci"),
        ("t", "s3/t"),
        ("s", "s"),
    ] {
        let query = Query::parse(written).unwrap().whole_for(&writer);
        assert_eq!(query.to_string(), whole);
        assert_eq!(query.read_by(&writer).to_string(), written);
        assert_eq!(query.read_by(&elsewhere).to_string(), whole);
    }
}

#[test]
fn a_backslash_escapes_a_reference_into_text() {
    assert_eq!(selectors(r"See \[[pr42]] and \\[[pr7]]"), ["pr7"]);
    let escaped: Vec<_> = bracketed_spans(r"See \[[pr42]]").collect();
    assert_eq!(
        escaped,
        [Bracketed {
            span: 4..13,
            selector: "pr42",
            escaped: true
        }]
    );
}
