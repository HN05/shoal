use super::*;

#[test]
fn reads_set_empty_and_unset_variables_apart() {
    let env = Environment::from_iter([("SET", "value"), ("EMPTY", "")]);
    assert_eq!(env.var("SET"), Some("value"));
    assert_eq!(env.nonempty("EMPTY"), None);
    assert!(env.is_set("EMPTY"));
    assert!(!env.is_nonempty("EMPTY"));
    assert!(!env.is_set("UNSET"));
    assert_eq!(env.path(), OsStr::new(""));
    assert!(env.home().is_err());
}

#[test]
fn with_and_without_leave_the_original_as_it_was() {
    let env = Environment::from_iter([("A", "1"), ("B", "2")]);
    let changed = env.with([("A", "3")]).without(["B"]);
    assert_eq!(changed.var("A"), Some("3"));
    assert!(!changed.is_set("B"));
    assert_eq!(env.var("A"), Some("1"));
    assert_eq!(env.var("B"), Some("2"));
}

#[test]
fn debug_lists_names_without_values() {
    let env = Environment::from_iter([("SHOAL_SCOPE_TOKEN", "secret")]);
    let printed = format!("{env:?}");
    assert!(!printed.contains("secret"), "{printed}");
    assert!(printed.contains("SHOAL_SCOPE_TOKEN"), "{printed}");
}
