use super::*;

const LOCATION: &str = "https://example.com/rules";

fn document(sections: &[(&str, &str)], user: &str) -> Document {
    Document {
        sections: (sections.iter())
            .map(|(source, text)| ((*source).to_owned(), section(source, LOCATION, text)))
            .collect(),
        user: user.to_owned(),
    }
}

#[test]
fn sections_come_first_in_source_order_above_the_users_text() {
    let rendered = render(&document(
        &[("work", "Work rule.\n"), ("personal", "Be brief.")],
        "# My notes\n",
    ));
    assert_eq!(
        rendered,
        "<!-- shoal:personal start: managed by Shoal from https://example.com/rules; edit there -->\n\
         Be brief.\n\
         <!-- shoal:personal end -->\n\
         \n\
         <!-- shoal:work start: managed by Shoal from https://example.com/rules; edit there -->\n\
         Work rule.\n\
         <!-- shoal:work end -->\n\
         \n\
         # My notes\n"
    );
}

#[test]
fn parsing_a_rendered_file_gives_back_its_sections_and_text() {
    for user in ["", "# My notes\n", "\n\nSpaced\n", "No newline"] {
        let written = document(&[("personal", "Be brief.")], user);
        assert_eq!(parse(&render(&written)).unwrap(), written, "{user:?}");
    }
}

#[test]
fn text_around_and_between_sections_is_the_users() {
    let text = format!(
        "Above\n{}Between\n{}Below\n",
        section("a", LOCATION, "A"),
        section("b", LOCATION, "B")
    );
    let parsed = parse(&text).unwrap();
    assert_eq!(parsed.user, "Above\nBetween\nBelow\n");
    assert_eq!(parsed.sections.keys().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn an_unmatched_marker_leaves_the_file_unread() {
    let start = section("a", LOCATION, "A");
    let unclosed = start.lines().take(2).collect::<Vec<_>>().join("\n");
    for text in [
        unclosed,
        "<!-- shoal:a end -->\n".to_owned(),
        format!("{start}{start}"),
    ] {
        assert!(parse(&text).is_err(), "{text}");
    }
}

#[test]
fn a_comment_that_only_looks_like_a_marker_is_the_users() {
    let text = "<!-- shoal:not a marker -->\n<!-- shoal:../x end -->\n";
    assert_eq!(parse(text).unwrap().user, text);
}
