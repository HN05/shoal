use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

pub(crate) fn clients() -> Vec<StoredClient> {
    vec![
        StoredClient {
            id: "https://quay.example.com".parse().unwrap(),
            approved_by: "HN05".into(),
            approved_at: at(1),
        },
        StoredClient {
            id: "com.example.quay".parse().unwrap(),
            approved_by: "HN05".into(),
            approved_at: at(2),
        },
    ]
}

pub(crate) fn devices() -> Vec<StoredDevice> {
    vec![StoredDevice {
        id: DeviceId::from("phone".to_owned()),
        client: "com.example.quay".parse().unwrap(),
        account: "HN05".into(),
        grant: DeviceGrant::User,
        name: "Quay on iPhone".parse().unwrap(),
        signed_in_at: at(3),
        last_used: at(4),
        renewal: StoredRenewal {
            generation: 2,
            hash: TokenHash::of("renewal"),
            key: crate::tokens::key("key"),
        },
    }]
}

pub(crate) fn access_tokens() -> Vec<StoredAccess> {
    vec![StoredAccess {
        hash: TokenHash::of("access"),
        device: DeviceId::from("phone".to_owned()),
        expires_at: at(5),
    }]
}
