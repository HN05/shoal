use shoal_protocol::hub::{MachineSelector, Member, directory::Directory};

use super::named_machine;

fn member(id: &str) -> Member {
    Member {
        name: format!("{id}-name"),
        ..Member::unlisted(id.to_owned().into())
    }
}

#[test]
fn an_empty_machine_names_the_machine_that_sent_the_start() {
    let directory = Directory {
        machines: vec![member("desk")],
        ..Directory::default()
    };
    let laptop = member("laptop");
    let named = named_machine(&directory, &MachineSelector::This, &laptop).unwrap();
    assert_eq!(named.id.as_str(), "laptop");
    let named = MachineSelector::Named("desk-name".into());
    let named = named_machine(&directory, &named, &laptop).unwrap();
    assert_eq!(named.id.as_str(), "desk");
}
