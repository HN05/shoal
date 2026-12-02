use super::*;

#[test]
fn only_a_space_with_changes_the_hub_lacks_is_unsent() {
    let space = |id: &str, unsent_since: Option<i64>| {
        let recorded = Recorded {
            unsent_since: unsent_since.map(UnixTime::from_seconds),
            ..Recorded::default()
        };
        (SpaceId::from(id.to_owned()), recorded)
    };
    let unsent = unsent_of(vec![space("fix", Some(5)), space("plan", None)]);
    let expected = HashMap::from([(SpaceId::from("fix".to_owned()), UnixTime::from_seconds(5))]);
    assert_eq!(unsent, expected);
}
