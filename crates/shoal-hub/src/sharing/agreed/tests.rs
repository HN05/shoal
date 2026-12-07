use super::*;

#[test]
fn only_the_copies_agreed_with_this_hub_count() {
    let hub: PublicKey = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        .parse()
        .unwrap();
    let other: PublicKey = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA"
        .parse()
        .unwrap();
    let agreement = |hub_key: &PublicKey, revision| Agreement {
        hub_key: hub_key.clone(),
        revision,
    };
    let (here, there) = (agreement(&hub, 3), agreement(&other, 4));
    let rows = vec![("here", (), &here), ("there", (), &there)];
    assert_eq!(agreed_with(rows, &hub), [("here", (), 3)]);
}

/// Copies a machine agreed on, of each kind's shape.
pub(super) fn agreed() -> Vec<AgreedCopy> {
    let [file, repository]: [SharedValue; 2] = values::tests::values().try_into().ok().unwrap();
    let copy = |kind: &str, key: &str, value, revision| AgreedCopy {
        kind: kind.to_owned(),
        key: key.to_owned(),
        value: Some(value),
        agreement: Agreement {
            hub_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
                .parse()
                .unwrap(),
            revision,
        },
    };
    vec![
        copy("file", "key-0", file, 1),
        copy("repository", "key-1", repository, 2),
    ]
}
