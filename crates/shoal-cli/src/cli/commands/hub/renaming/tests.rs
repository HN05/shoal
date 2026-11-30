use shoal_protocol::hub::{FetchedFrom, Member};

use super::*;

fn renamed(fetched_from: Vec<FetchedFrom>) -> Renamed {
    let mut member = Member::unlisted("m1".to_owned().into());
    member.name = "desk".into();
    member.number = 2.into();
    Renamed {
        previous: "laptop".into(),
        member,
        fetched_from,
    }
}

#[test]
fn a_rename_names_the_member_by_its_number_and_both_names() {
    let now = UnixTime::from_seconds(1_800_000_000);
    let message = renamed_message(&renamed(Vec::new()), now);
    assert_eq!(message, "Renamed machine 2 laptop to desk (m1)");
}

#[test]
fn a_rename_lists_the_settings_other_machines_fetched_from_it() {
    let now = UnixTime::from_seconds(1_800_000_000);
    let fetched = FetchedFrom {
        setting: "machine.proxies.gateway.key".into(),
        requester: "studio".into(),
        last_at: now,
    };
    let message = renamed_message(&renamed(vec![fetched]), now);
    let lines: Vec<_> = message.lines().collect();
    assert_eq!(lines.len(), 3, "{message}");
    assert!(lines[1].contains("on = \"desk\""), "{message}");
    assert_eq!(
        lines[2],
        format!(
            "  machine.proxies.gateway.key on studio, last {}",
            now.local_ago(now)
        )
    );
}
