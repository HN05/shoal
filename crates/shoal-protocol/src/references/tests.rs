use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

use super::*;

fn entity(selector: &str, name: &str, state: &str) -> Mentioned {
    let selector: Selector = selector.parse().unwrap();
    Mentioned {
        selector,
        numbers: Vec::new(),
        kind: selector.kind(),
        name: Some(name.to_owned()),
        state: Some(state.to_owned()),
        url: None,
    }
}

fn mention(written: &str, selector: &str, entities: Vec<Mentioned>) -> Mention {
    Mention {
        written: written.to_owned(),
        selector: selector.parse().unwrap(),
        total: entities.len(),
        entities,
    }
}

fn reader(space: u32) -> Reader {
    Reader {
        repository: Some(RepositoryNumber::new(12)),
        space: Some(SpaceNumber::new(space)),
    }
}

#[test]
fn a_thread_reads_as_its_readers_own_number() {
    let mut thread = entity("s3/t5", "Lease race", "open");
    thread.numbers = vec!["s3/t5".parse().unwrap(), "s12/t7".parse().unwrap()];
    let mention = mention("t5", "s3/t5", vec![thread]);
    let read = |space| mention.clone().read_by(&reader(space)).selector.to_string();
    assert_eq!(read(3), "t5");
    assert_eq!(read(12), "t7");
    assert_eq!(read(40), "s3/t5");
}

#[test]
fn a_sets_step_reads_without_the_readers_owner() {
    let members = vec![entity("s14", "Pack old history", "working")];
    let read = mention("i42/s", "r12/i42/s", members).read_by(&reader(3));
    assert_eq!(read.selector.to_string(), "i42/s");
    let elsewhere = Reader {
        repository: Some(RepositoryNumber::new(13)),
        ..reader(3)
    };
    let members = vec![entity("s14", "Pack old history", "working")];
    let read = mention("i42/s", "r12/i42/s", members).read_by(&elsewhere);
    assert_eq!(read.selector.to_string(), "r12/i42/s");
}

#[test]
fn text_names_each_reference_with_what_it_named() {
    let references = [
        Reference::Entities(mention(
            "r12/pr42",
            "pr42",
            vec![entity("pr42", "Fix login", "open")],
        )),
        Reference::Entities(mention("t", "t", Vec::new())),
    ];
    let text = "See [[r12/pr42]], [[t]], [[s9]] and `[[r12/pr42]]`.";
    assert_eq!(
        rendered(text, &references),
        "See pr42 (Fix login, open), t (none), [[s9]] and `[[r12/pr42]]`."
    );
}

#[test]
fn a_large_set_lists_its_first_members_and_counts_the_rest() {
    let members: Vec<Mentioned> = (1..=7)
        .map(|number| entity(&format!("s{number}"), "x", "idle"))
        .collect();
    let mut set = mention("m1/s", "m1/s", members);
    set.total = 30;
    let text = set.text();
    assert!(text.starts_with("m1/s (s1 (x, idle); "), "{text}");
    assert!(text.ends_with("; and 25 more)"), "{text}");
}

#[test]
fn quoted_writers_name_each_entity_by_its_whole_selector() {
    let first = [mention(
        "t5",
        "s3/t5",
        vec![entity("s3/t5", "Lease race", "open")],
    )];
    let second = [mention(
        "t5",
        "s12/t5",
        vec![entity("s12/t5", "Docs", "open")],
    )];
    let mut quoted = Vec::new();
    let text = format!(
        "{}. {}.",
        quote("See [[t5]]", &first, &mut quoted),
        quote("Not [[t5]]", &second, &mut quoted)
    );
    assert_eq!(text, "See [[s3/t5]]. Not [[s12/t5]].");
    assert_eq!(
        rendered_mentions(&text, &quoted),
        "See s3/t5 (Lease race, open). Not s12/t5 (Docs, open)."
    );
}

#[test]
fn quoted_snapshots_of_one_set_stay_apart_and_equal_ones_join() {
    let before = [mention(
        "pr",
        "r12/pr",
        vec![entity("r12/pr4", "Fix login", "open")],
    )];
    let after = [mention(
        "pr",
        "r12/pr",
        vec![entity("r12/pr5", "Docs", "open")],
    )];
    let mut quoted = Vec::new();
    let texts = [
        quote("[[pr]]", &before, &mut quoted),
        quote("[[pr]]", &after, &mut quoted),
        quote("[[pr]]", &before, &mut quoted),
    ];
    assert_eq!(texts, ["[[r12/pr]]", "[[r12/pr~2]]", "[[r12/pr]]"]);
    assert_eq!(
        rendered_mentions(&texts.join(" "), &quoted),
        "r12/pr (r12/pr4 (Fix login, open)) r12/pr (r12/pr5 (Docs, open)) \
         r12/pr (r12/pr4 (Fix login, open))"
    );
}

#[test]
fn a_labelled_text_of_several_lines_is_a_block_of_its_own() {
    let pr = [mention(
        "pr42",
        "r12/pr42",
        vec![entity("r12/pr42", "Fix login", "open")],
    )];
    let mut quoted = Vec::new();
    let listed = quote("- Fix:\n\n    See [[pr42]]", &pr, &mut quoted);
    let fenced = quote("~~~\nshoal view\n~~~", &[], &mut quoted);
    let text = format!("{}\n\n{}", labelled("A:", &listed), labelled("B:", &fenced));
    assert_eq!(
        rendered_mentions(&text, &quoted),
        "A:\n\n- Fix:\n\n    See r12/pr42 (Fix login, open)\n\nB:\n\n~~~\nshoal view\n~~~"
    );
    assert_eq!(labelled("A:", "See it"), "A: See it");
}

#[test]
fn a_label_with_an_unpaired_backtick_keeps_a_one_line_quote_apart() {
    let pr = [mention(
        "pr42",
        "r12/pr42",
        vec![entity("r12/pr42", "Fix login", "open")],
    )];
    let mut quoted = Vec::new();
    let one_line = quote("See [[pr42]] and `x`", &pr, &mut quoted);
    let text = labelled("Retry `fetch:", &one_line);
    assert_eq!(
        rendered_mentions(&text, &quoted),
        "Retry `fetch:\n\nSee r12/pr42 (Fix login, open) and `x`"
    );
}

#[test]
fn a_quoted_text_closes_the_code_fence_it_leaves_open() {
    let pr = [mention(
        "pr42",
        "r12/pr42",
        vec![entity("r12/pr42", "Fix login", "open")],
    )];
    let mut quoted = Vec::new();
    let first = quote("Run:\n~~~~\nshoal view", &[], &mut quoted);
    let closed = quote("Run:\n```\nshoal view\n```", &[], &mut quoted);
    assert_eq!(closed, "Run:\n```\nshoal view\n```");
    let second = quote("See [[pr42]]", &pr, &mut quoted);
    let text = format!("{first}\nB: {second}");
    assert_eq!(
        rendered_mentions(&text, &quoted),
        "Run:\n~~~~\nshoal view\n~~~~\nB: See r12/pr42 (Fix login, open)"
    );
}

#[test]
fn a_quoted_text_with_an_unpaired_backtick_ends_its_paragraph() {
    let pr = [mention(
        "pr42",
        "r12/pr42",
        vec![entity("r12/pr42", "Fix login", "open")],
    )];
    let mut quoted = Vec::new();
    let said = quote("Run `then [[pr42]]", &pr, &mut quoted);
    let paired = quote("Run `shoal view`", &[], &mut quoted);
    assert_eq!(paired, "Run `shoal view`");
    let text = format!("A: {said}\nReply with `shoal send t3`");
    assert_eq!(
        rendered_mentions(&text, &quoted),
        "A: Run `then r12/pr42 (Fix login, open)\n\n\nReply with `shoal send t3`"
    );
}

#[test]
fn a_quoted_text_escapes_each_reference_it_did_not_resolve() {
    let space = [mention("s3", "s3", vec![entity("s3", "Docs", "working")])];
    let mut quoted = Vec::new();
    let unresolved = quote(r"See [[s3]] and \[[s4]]", &[], &mut quoted);
    let note = quote("Read [[s3]]", &space, &mut quoted);
    assert_eq!(unresolved, r"See \[[s3]] and \[[s4]]");
    assert_eq!(
        rendered_mentions(&format!("{unresolved}\n{note}"), &quoted),
        "See [[s3]] and [[s4]]\nRead s3 (Docs, working)"
    );
}

#[test]
fn a_plain_text_reads_as_written_beside_a_reference_of_its_selector() {
    let pr = [mention(
        "r12/pr42",
        "r12/pr42",
        vec![entity("r12/pr42", "Fix login", "open")],
    )];
    let written = "Thread [[r12/pr42]], not `[[r12/pr42]]`";
    let text = labelled(written, "See [[r12/pr42]]");
    assert_eq!(
        rendered_mentions(&text, &pr),
        format!("{written} See r12/pr42 (Fix login, open)")
    );
}
