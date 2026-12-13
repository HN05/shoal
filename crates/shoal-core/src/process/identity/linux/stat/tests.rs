use super::*;

#[test]
fn a_stat_record_s_fields_follow_the_last_parenthesis() {
    let stat = Stat::parse(42, "42 (a (b) c) S 1 43 42 0\n");

    assert_eq!(stat.text(Field::State).unwrap(), "S");
    assert_eq!(stat.number::<u32>(Field::Parent).unwrap(), 1);
    assert_eq!(stat.number::<u32>(Field::Group).unwrap(), 43);
}

#[test]
fn minus_one_means_no_process_group() {
    let stat = Stat::parse(42, "42 (worker) S 1 -1 42 0 -1\n");

    assert_eq!(stat.number::<u32>(Field::Group).unwrap(), 0);
    assert_eq!(stat.number::<i32>(Field::ForegroundGroup).unwrap(), -1);
}

#[test]
fn a_missing_field_names_the_process_and_the_field() {
    for record in ["42 (gone)", "42 no name", "42 (short) S 1"] {
        let missing = Stat::parse(42, record).text(Field::Group).unwrap_err();
        let message = format!("{missing:#}");
        assert!(
            message.contains("process 42") && message.contains("process group"),
            "{record:?}: {message}"
        );
    }
}

#[test]
fn an_invalid_field_names_the_process_the_field_and_its_text() {
    let stat = Stat::parse(42, "42 (a) S 1 x7 42 0\n");

    let invalid = stat.number::<u32>(Field::Group).unwrap_err();
    let message = format!("{invalid:#}");
    assert!(
        message.contains("process 42") && message.contains("process group \"x7\""),
        "{message}"
    );
}

#[test]
fn a_zombie_or_dead_process_has_exited() {
    let exited = |state: &str| {
        Stat::parse(42, &format!("42 (a) {state} 1 42"))
            .exited()
            .unwrap()
    };
    assert!(exited("Z"));
    assert!(exited("X"));
    assert!(!exited("S"));
    assert!(Stat::parse(42, "42 (a)").exited().is_err());
}
