use super::*;

#[test]
fn only_the_copies_agreed_with_this_hub_count() {
    let hub: PublicKey = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        .parse()
        .unwrap();
    let other: PublicKey = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA"
        .parse()
        .unwrap();
    let row = |key: &str, hub_key: &PublicKey, revision| {
        let agreement = Agreement {
            hub_key: hub_key.clone(),
            revision,
        };
        (key.to_owned(), (), agreement)
    };
    let rows = vec![row("here", &hub, 3), row("there", &other, 4)];
    assert_eq!(agreed_with(rows, &hub), [("here".to_owned(), (), 3)]);
}
