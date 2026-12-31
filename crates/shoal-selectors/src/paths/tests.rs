use super::*;

fn parsed(text: &str) -> Vec<String> {
    let paths = Path::parse_all(text).unwrap();
    paths.iter().map(Path::to_string).collect()
}

fn refused(text: &str) -> String {
    Path::parse_all(text).unwrap_err().to_string()
}

#[test]
fn a_comma_between_slashes_names_siblings() {
    assert_eq!(
        parsed("s:blocked,waiting/name,priority"),
        ["s:blocked,waiting/name", "s:blocked,waiting/priority"]
    );
    assert_eq!(parsed("s3/pr,i"), ["s3/pr", "s3/i"]);
    assert_eq!(parsed("s3/pr,i/s"), ["s3/pr/s", "s3/i/s"]);
}

#[test]
fn a_member_follows_entities_one_entity_or_the_current_one() {
    let path = &Path::parse_all("m1/memory/free").unwrap()[0];
    assert_eq!(path.member, Some(Member::Property(Property::MemoryFree)));
    assert_eq!(parsed("s12/progress"), ["s12/progress"]);
    assert_eq!(parsed("./name"), ["./name"]);
    assert_eq!(parsed("s3/.."), ["s3/.."]);
    assert_eq!(parsed("s3/../name"), ["s3/../name"]);
    assert_eq!(parsed("../name"), ["../name"]);
    assert_eq!(
        parsed("m:online/s[priority>80 & !done]/pr:failing"),
        ["m:online/s[priority>80 & !done]/pr:failing"]
    );
}

#[test]
fn a_group_names_each_property_below_it() {
    assert_eq!(parsed("m/memory"), ["m/memory/free"]);
}

#[test]
fn a_member_its_kind_lacks_is_refused_naming_what_it_holds() {
    let message = refused("m/disk/free,total");
    assert!(message.contains("a machine holds no `disk`"), "{message}");
    assert!(message.contains("memory/free"), "{message}");
    assert!(message.contains("usage"), "{message}");
    let message = refused("pr42/progress");
    assert!(message.contains("a PR holds no `progress`"), "{message}");
    let message = refused("name");
    assert!(
        message.contains("name the entity first, as in ./name"),
        "{message}"
    );
    let message = refused("s3/space");
    assert!(message.contains("say `s3/s`"), "{message}");
}

#[test]
fn a_word_after_a_property_or_its_group_is_the_step_refused() {
    let message = refused("m/name/s");
    assert!(message.contains("`name` is a property"), "{message}");
    assert!(message.contains("no `s` follows"), "{message}");
    let message = refused("m2/memory/used");
    assert!(
        message.contains("`memory` holds no `used`; it holds memory/free"),
        "{message}"
    );
}

#[test]
fn a_current_entity_checks_its_member_once_its_kind_is_known() {
    let path = &Path::parse_all("./priority").unwrap()[0];
    assert_eq!(path.check(Kind::Space), Ok(()));
    let message = path.check(Kind::Machine).unwrap_err().to_string();
    assert!(
        message.contains("a machine holds no `priority`"),
        "{message}"
    );
}

#[test]
fn a_condition_keeps_its_slashes_and_quoted_text() {
    assert_eq!(
        parsed("m[memory/free<2GiB | paused]"),
        ["m[memory/free<2GiB | paused]"]
    );
    assert_eq!(parsed(r#"s[name="a/b,c]"]/pr"#), [r#"s[name="a/b,c]"]/pr"#]);
    let message = refused("m[memory/free<2GiB");
    assert!(message.contains("no `]` closes"), "{message}");
}

#[test]
fn filters_and_a_condition_on_one_step_are_refused_with_the_condition_for_both() {
    let message = refused("s:-done[priority>80]");
    assert!(message.contains("'s[!done & priority>80]'"), "{message}");
    let message = refused("m1/s:blocked,waiting[worktree]/pr");
    assert!(
        message.contains("'m1/s[(blocked | waiting) & worktree]/pr'"),
        "{message}"
    );
}

#[test]
fn a_condition_without_states_keeps_the_default_filter() {
    let walked = |text: &str| match Query::parse(text).unwrap() {
        Query::Set(set) => set
            .walk()
            .pop()
            .unwrap()
            .filters
            .map(|filters| filters.to_string()),
        Query::One(_) => None,
    };
    assert_eq!(walked("r12/pr[conflicted]").as_deref(), Some(":open"));
    assert_eq!(walked("r12/pr[merged | draft]"), None);
}

#[test]
fn a_word_after_a_section_with_named_entries_names_one() {
    let path = &Path::parse_all("r3/branches/feature/login").unwrap()[0];
    let entry = Member::Entry {
        section: Section::Branches,
        name: "feature/login".into(),
    };
    assert_eq!(path.member, Some(entry));
    for name in ["a,b.md", "a[1.md", "say \"hi\".md", "notes/a:b.md"] {
        let text = format!("s12/files/{name}");
        assert_eq!(parsed(&text), std::slice::from_ref(&text));
    }
    let message = refused("s12/progress/steps");
    assert!(
        message.contains("a path names no entry `steps` of `progress`"),
        "{message}"
    );
}
