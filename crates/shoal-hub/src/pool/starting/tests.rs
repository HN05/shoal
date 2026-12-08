use shoal_protocol::hub::{MachineSelector, Member, MemberKind, directory::Directory};

use super::named_machine;

fn member(id: &str, kind: MemberKind) -> Member {
    Member {
        name: format!("{id}-name"),
        kind,
        ..Member::unlisted(id.to_owned().into())
    }
}

#[test]
fn an_empty_machine_names_the_machine_that_sent_the_start() {
    let directory = Directory {
        machines: vec![member("desk", MemberKind::Machine)],
        ..Directory::default()
    };
    let laptop = member("laptop", MemberKind::Machine);
    let named = named_machine(&directory, &MachineSelector::This, &laptop).unwrap();
    assert_eq!(named.id.as_str(), "laptop");
    let named = MachineSelector::Named("desk-name".into());
    let named = named_machine(&directory, &named, &laptop).unwrap();
    assert_eq!(named.id.as_str(), "desk");
}

#[test]
fn a_device_names_no_machine_by_an_empty_machine() {
    let phone = member("phone", MemberKind::Device);
    let directory = Directory::default();
    let refused = named_machine(&directory, &MachineSelector::This, &phone);
    let refused = format!("{:#}", refused.unwrap_err());
    assert!(refused.contains("is no machine"), "{refused}");
}
