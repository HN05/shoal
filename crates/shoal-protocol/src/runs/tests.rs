use super::*;

#[test]
fn a_command_key_records_its_name_or_its_arguments() {
    let named = CommandKey::Named("test".into());
    let argv = CommandKey::Argv(vec!["cargo".into(), "test".into()]);
    assert_eq!(
        serde_json::to_string(&named).unwrap(),
        r#"{"named":"test"}"#
    );
    assert_eq!(
        serde_json::to_string(&argv).unwrap(),
        r#"{"argv":["cargo","test"]}"#
    );
    assert_eq!(named.to_string(), "test");
    assert_eq!(argv.to_string(), "cargo test");
}

#[test]
fn a_command_s_family_is_its_words_before_the_first_option() {
    let family = |words: &[&str]| {
        let key = CommandKey::Argv(words.iter().map(|&word| word.into()).collect());
        key.family().map(|family| family.join(" "))
    };
    let nextest = family(&["cargo", "nextest", "run", "-E", "test(x)", "more"]);
    assert_eq!(nextest.as_deref(), Some("cargo nextest run"));
    assert_eq!(family(&["cargo", "build"]).as_deref(), Some("cargo build"));
    assert_eq!(CommandKey::Named("test".into()).family(), None);
}
