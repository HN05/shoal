use super::*;

/// The hub's copies of each kind's shape, and of a removed item.
pub(super) fn copies() -> Vec<HubCopy> {
    let [file, repository]: [SharedValue; 2] = values::tests::values().try_into().ok().unwrap();
    vec![
        HubCopy {
            kind: "file".to_owned(),
            key: "key-0".to_owned(),
            value: Some(file),
            revision: 1,
        },
        HubCopy {
            kind: "repository".to_owned(),
            key: "key-1".to_owned(),
            value: Some(repository),
            revision: 2,
        },
        HubCopy {
            kind: "file".to_owned(),
            key: "gone".to_owned(),
            value: None,
            revision: 3,
        },
    ]
}
