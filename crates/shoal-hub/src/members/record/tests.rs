use super::*;

pub(super) fn members() -> Vec<HubMember> {
    let member = |(id, number, key): (&str, Option<u32>, u8), stored| HubMember {
        id: MemberId::from(id.to_owned()),
        number: number.map(MemberNumber::new),
        key: PublicKey::try_from([key; 32].as_slice()).unwrap(),
        battery: (key == 3).then_some(true),
        availability: match key {
            3 => AvailabilitySetting::Intermittent,
            _ => AvailabilitySetting::Auto,
        },
        stored,
    };
    let at = UnixTime::from_seconds;
    let [laptop, desk, server] = [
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
            restart: None,
            refused: None,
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
    ];
    vec![
        member(("laptop", Some(1), 1), laptop),
        member(("desk", None, 2), desk),
        member(("server", None, 3), server),
        member(
            ("tablet", Some(3), 5),
            StoredMember {
                restart: Some(PlannedRestart::Away {
                    since: at(10),
                    dropped_at: at(11),
                    at_risk: true,
                }),
                ..StoredMember::new("tablet", at(10))
            },
        ),
        member(
            ("studio", Some(4), 6),
            StoredMember {
                restart: Some(PlannedRestart::Announced { since: at(12) }),
                ..StoredMember::new("studio", at(12))
            },
        ),
        member(
            ("console", Some(5), 7),
            StoredMember {
                refused: Some(ProvenRefusals {
                    last_at: at(14),
                    at_risk: true,
                }),
                ..StoredMember::new("console", at(13))
            },
        ),
        HubMember {
            availability: AvailabilitySetting::AlwaysOn,
            ..member(
                ("phone", Some(2), 4),
                StoredMember {
                    revoked_at: Some(at(9)),
                    ..StoredMember::new("phone", at(9))
                },
            )
        },
    ]
}
