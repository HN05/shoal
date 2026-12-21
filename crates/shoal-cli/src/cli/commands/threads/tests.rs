use super::*;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn a_thread_is_linked_as_related_and_unlinked_with_or_without_it() {
    let number = |words: &[&str], linked| linked_thread(args(words), linked);
    let named = |words: &[&str], linked| number(words, linked).unwrap().thread().to_string();
    assert_eq!(named(&["s3/t2", "related"], true), "s3/t2");
    assert_eq!(named(&["s3/t2"], false), "s3/t2");
    assert!(number(&["s3/t2", "assigned"], true).is_err());
    assert!(number(&["s3/t2"], true).is_err());
    assert!(number(&["3.2", "related"], true).is_err());
    // Linking names another space's thread by its whole selector.
    assert!(number(&["t2", "related"], true).is_err());
}

fn data(reason: Option<&str>) -> OutcomeData {
    OutcomeData {
        of: None,
        reason: reason.map(str::to_owned),
        issue: None,
    }
}

#[test]
fn resolving_needs_an_outcome_unless_it_reopens() {
    assert!(resolving(None, data(None), false).is_err());
    let reopen = resolving(None, data(None), true).unwrap();
    assert!(reopen.outcome.is_none());
    let withdrawn = resolving(Some(OutcomeKind::Withdrawn), data(Some("Moot")), false).unwrap();
    assert_eq!(
        (withdrawn.outcome, withdrawn.reason.as_deref()),
        (Some(OutcomeKind::Withdrawn), Some("Moot"))
    );
}

#[test]
fn a_thread_shows_whose_turn_it_is_or_how_it_ended() {
    let thread = |posts: serde_json::Value, resolution: Option<serde_json::Value>| {
        let mut thread = serde_json::json!({
            "id": 1, "space_number": 2, "item": 3, "space_id": "w1", "space": "cache",
            "kind": "question", "name": "Which layout?", "opener": "space",
            "holder": {"kind": "user"}, "created_at": 0, "posts": posts,
        });
        if let Some(resolution) = resolution {
            thread["resolution"] = resolution;
        }
        serde_json::from_value::<shoal_protocol::threads::Thread>(thread).unwrap()
    };
    let post = |side: &str| serde_json::json!({"id": 1, "number": 1, "created_at": 0, "side": side, "sender": "space", "text": "A?"});
    assert_eq!(
        render::status(&thread(serde_json::json!([]), None)),
        "empty"
    );
    let asked = thread(serde_json::json!([post("opener")]), None);
    assert_eq!(render::status(&asked), "waiting for the user");
    let answered = thread(serde_json::json!([post("holder")]), None);
    assert_eq!(render::status(&answered), "waiting for cache");
    let mut held = asked.clone();
    held.held = true;
    assert!(render::status(&held).starts_with("pending"));
    let withdrawn = serde_json::json!({
        "outcome": "withdrawn", "by": "space", "resolved_at": 0,
    });
    let resolved = thread(serde_json::json!([post("opener")]), Some(withdrawn));
    assert_eq!(render::status(&resolved), "withdrawn");
}

#[test]
fn a_post_shows_its_code_where_it_is_now() {
    let code = serde_json::json!({
        "id": 1, "space": {"id": "w1", "name": "cache", "number": 3},
        "original": {"path": "src/parse.rs", "lines": {"start": 39, "end": 52}},
        "latest": {"path": "src/parser.rs", "lines": {"start": 41, "end": 55}},
        "snippet": "fn parse() {\n}", "state": "changed",
    });
    let code: shoal_protocol::code::CodeRef = serde_json::from_value(code).unwrap();
    assert_eq!(
        render::code_lines(&code),
        [
            "    Code: src/parser.rs:42-55 (changed) in s3 cache",
            "      fn parse() {",
            "      }",
        ]
    );
}

#[test]
fn a_reply_wait_names_the_thread_by_the_first_space_that_numbers_it() {
    let thread = serde_json::json!({
        "id": 1, "space_number": 2, "item": 2, "space_id": "w1", "space": "cache",
        "kind": "question", "name": "Which database?", "opener": "space",
        "holder": {"kind": "space", "id": "w2"}, "created_at": 0, "posts": [],
        "numbers": [
            {"space_id": "w1", "space_number": 1, "item": 1},
            {"space_id": "w2", "space_number": 2, "item": 2},
        ],
    });
    let mut thread: shoal_protocol::threads::Thread = serde_json::from_value(thread).unwrap();
    let (space, item) = posting::addressed(&thread);
    assert_eq!((space.to_string(), item), ("w1".to_owned(), 1));
    // Once w1 goes, w2 is the first space that numbers it.
    thread.numbers.remove(0);
    let (space, item) = posting::addressed(&thread);
    assert_eq!((space.to_string(), item), ("w2".to_owned(), 2));
}

fn question() -> shoal_protocol::threads::Thread {
    let thread = serde_json::json!({
        "id": 1, "space_number": 1, "item": 1, "space_id": "w1", "space": "cache",
        "kind": "question", "name": "Which database?", "opener": "user",
        "holder": {"kind": "space", "id": "w1"}, "created_at": 0, "posts": [],
    });
    serde_json::from_value(thread).unwrap()
}

#[test]
fn an_invitation_names_the_parties_it_invited() {
    let thread = question();
    let post = serde_json::json!({
        "id": 2, "number": 2, "created_at": 0, "sender": "user", "text": "You own the API",
        "invited": [{"kind": "space", "id": "w2", "name": "api", "number": 2}, {"kind": "user"}],
    });
    let post: shoal_protocol::threads::Post = serde_json::from_value(post).unwrap();
    let palette = crate::cli::output::Palette::stdout(true);
    assert_eq!(
        render::post_lines(&thread, 2, &post, palette),
        [
            "  #2 the user invited s2 api, the user",
            "    You own the API"
        ]
    );
}

#[test]
fn an_amended_post_says_so_in_its_heading() {
    let post = serde_json::json!({
        "id": 2, "number": 2, "created_at": 0, "amended_at": 60, "sender": "user",
        "side": "opener", "text": "Use 8081",
    });
    let post: shoal_protocol::threads::Post = serde_json::from_value(post).unwrap();
    let palette = crate::cli::output::Palette::stdout(true);
    assert_eq!(
        render::post_lines(&question(), 2, &post, palette)[0],
        "  #2 the user, amended"
    );
}

#[test]
fn a_post_s_reactions_list_each_reaction_once_with_its_parties() {
    let post = serde_json::json!({
        "id": 2, "number": 2, "created_at": 0, "sender": "user", "text": "Use 8081",
        "side": "opener",
        "reactions": [
            {"reaction": "+1", "by": {"kind": "space", "id": "w2", "name": "api", "number": 2}},
            {"reaction": "eyes", "by": {"kind": "user"}},
            {"reaction": "+1", "by": {"kind": "user"}},
        ],
    });
    let post: shoal_protocol::threads::Post = serde_json::from_value(post).unwrap();
    let palette = crate::cli::output::Palette::stdout(true);
    let lines = render::post_lines(&question(), 2, &post, palette);
    assert_eq!(
        lines.last().map(String::as_str),
        Some("    Reactions: +1 by s2 api, the user; eyes by the user")
    );
}

#[test]
fn the_answer_picker_s_header_stays_within_its_bytes() {
    let number = shoal_protocol::item_numbers::ItemNumber {
        space: 3.into(),
        item: 2,
    };
    let lines = (0..200).map(|_| "label ".repeat(200));
    let header = listing::header(lines, number);
    assert!(header.len() <= 8 * 1024, "{}", header.len());
    assert!(
        header.ends_with("(shoal view s3/t2 shows the rest)"),
        "{header}"
    );
    let short = listing::header(["Which?".to_owned()].into_iter(), number);
    assert_eq!(short, "Which?");
}

#[test]
fn a_thread_names_who_keeps_it_and_why() {
    let holds: Vec<shoal_protocol::threads::ThreadHold> = serde_json::from_value(serde_json::json!([
        {"by": "user", "reason": "The design note", "created_at": 0},
        {"by": "space", "space": {"id": "w1", "name": "cache", "number": 3}, "created_at": 0},
        {"by": "review", "review": 4, "workspace": {"id": "w2", "name": "fix", "number": 5}, "created_at": 0},
    ]))
    .unwrap();
    let kept: Vec<String> = holds.iter().map(render::kept_by).collect();
    assert_eq!(
        kept,
        [
            "the user: The design note",
            "s3 cache",
            "review 4 of s5 fix"
        ]
    );
}
