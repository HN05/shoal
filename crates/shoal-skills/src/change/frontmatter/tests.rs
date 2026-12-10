use super::*;

fn named(name: Option<&str>, description: Option<&str>) -> Fields {
    Fields {
        name: name.map(str::to_owned),
        description: description.map(str::to_owned),
    }
}

#[test]
fn plain_quoted_and_block_values_read() {
    let text = "---\nname: review\ndescription: 'It''s a check'\n---\n# Body\n";
    assert_eq!(fields(text), named(Some("review"), Some("It's a check")));
    let block = "---\nname: \"review\"\ndescription: >\n  Check a PR\n  before merging\nlicense: MIT\n---\n";
    assert_eq!(
        fields(block),
        named(Some("review"), Some("Check a PR before merging"))
    );
}

#[test]
fn missing_empty_and_unclosed_frontmatter_read_nothing() {
    assert_eq!(fields("# Just a heading\n"), Fields::default());
    assert_eq!(fields("---\nname:\n---\n"), Fields::default());
    assert_eq!(fields("---\nname: open\n"), Fields::default());
    // A key that only starts with the name is another key.
    assert_eq!(fields("---\nnamespace: x\n---\n"), Fields::default());
}

#[test]
fn a_file_without_frontmatter_gets_one_that_reads_back() {
    let missing = named(Some("notes"), Some("Say \"hi\"\\now"));
    let written = with_fields("# Notes\n", &missing);
    assert_eq!(
        written,
        "---\nname: notes\ndescription: \"Say \\\"hi\\\"\\\\now\"\n---\n\n# Notes\n"
    );
    assert_eq!(fields(&written), missing);
}

#[test]
fn missing_fields_join_the_frontmatter_and_the_rest_stays() {
    let text = "---\nname: notes\nlicense: MIT\n---\nBody\n";
    let written = with_fields(text, &named(None, Some("Notes")));
    assert_eq!(
        written,
        "---\ndescription: \"Notes\"\nname: notes\nlicense: MIT\n---\nBody\n"
    );
    assert_eq!(with_fields(text, &Fields::default()), text);
}

#[test]
fn an_empty_key_is_filled_in_rather_than_repeated() {
    let text = "---\nname: notes\ndescription:\nlicense: MIT\n---\nBody\n";
    let written = with_fields(text, &named(None, Some("Notes")));
    assert_eq!(
        written,
        "---\ndescription: \"Notes\"\nname: notes\nlicense: MIT\n---\nBody\n"
    );
    let block = "---\nname: notes\ndescription: >\n\nlicense: MIT\n---\nBody\n";
    let written = with_fields(block, &named(None, Some("Notes")));
    assert_eq!(written.matches("description").count(), 1, "{written}");
    assert!(written.contains("license: MIT"), "{written}");
}

#[test]
fn a_comment_after_a_plain_value_is_no_part_of_it() {
    let text = "---\nname: notes # the short name\ndescription: \"Use #tags\" # quoted\n---\n";
    assert_eq!(fields(text), named(Some("notes"), Some("Use #tags")));
    assert_eq!(
        fields("---\nname: c#sharp\n---\n").name.as_deref(),
        Some("c#sharp")
    );
    assert_eq!(fields("---\ndescription: # TODO\n---\n"), Fields::default());
}
