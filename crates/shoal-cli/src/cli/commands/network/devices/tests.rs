use shoal_protocol::devices::{Client, Device, DeviceGrant};

use super::*;

fn clients(now: UnixTime) -> Vec<ClientDevices> {
    let device = |id: &str, name: &str| Device {
        id: id.to_owned().into(),
        client: "https://quay.example.com".parse().unwrap(),
        account: "HN05".into(),
        grant: DeviceGrant::User,
        name: name.parse().unwrap(),
        signed_in_at: now,
        last_used: now,
    };
    vec![ClientDevices {
        client: Client {
            id: "https://quay.example.com".parse().unwrap(),
            approved_by: "HN05".into(),
            approved_at: now,
        },
        devices: vec![device("d1", "Quay on iPhone"), device("d2", "Quay")],
    }]
}

#[test]
fn a_client_lists_who_approved_it_then_each_device_s_name_id_and_last_use() {
    let now = UnixTime::from_seconds(1_800_000_000);
    let lines = client_lines(&clients(now), Palette::stdout(false), now);
    let ago = now.local_ago(now);
    assert_eq!(
        lines[0],
        format!("https://quay.example.com, approved by HN05 {ago}")
    );
    assert_eq!(lines.len(), 3, "{lines:?}");
    for (line, (name, id)) in lines[1..]
        .iter()
        .zip([("Quay on iPhone", "d1"), ("Quay", "d2")])
    {
        let cells: Vec<&str> = line.split_whitespace().collect();
        assert!(line.starts_with(&format!("  {name}")), "{line}");
        assert!(cells.contains(&id), "{line}");
        assert!(line.ends_with(&format!("used {ago}")), "{line}");
    }
}
