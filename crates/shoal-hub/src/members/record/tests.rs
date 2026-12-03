use super::*;

pub(super) fn members() -> Vec<StoredMember> {
    let at = UnixTime::from_seconds;
    vec![
        StoredMember::new("laptop", at(1)),
        StoredMember {
            name: "desk".to_owned(),
            joined_at: at(2),
            version: Some("0.21.0".to_owned()),
            last_seen: Some(at(3)),
            revoked_at: Some(at(4)),
            present_since: Some(at(5)),
            drop_alerted: Some(at(6)),
            dark_at: Some(at(7)),
            takeover_after_minutes: Some(30),
            link: None,
            leaving: false,
        },
        StoredMember {
            link: Some(OpenLink {
                token: 8,
                run: "run".to_owned(),
            }),
            leaving: true,
            ..StoredMember::new("server", at(8))
        },
    ]
}
