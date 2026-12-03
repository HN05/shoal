use super::*;
use crate::removed_operations::{Import, RecordMove};

fn import() -> RemovedOperation {
    RemovedOperation::Import(Import {
        ticket: "t".to_owned().into(),
    })
}

fn moved() -> RemovedOperation {
    RemovedOperation::Move(RecordMove {
        ticket: "t".to_owned().into(),
        machine: "laptop".to_owned(),
        member: "machine-1".into(),
    })
}

#[test]
fn a_record_opens_once_the_hub_says_its_space_is_this_machines() {
    for operation in [import(), moved()] {
        assert_eq!(settled(&operation, Holder::Here), Settled::Opens);
    }
}

#[test]
fn a_record_goes_once_the_hub_says_its_space_is_the_other_machines() {
    for operation in [import(), moved()] {
        assert!(
            matches!(settled(&operation, Holder::There), Settled::Goes(_)),
            "{operation:?}"
        );
    }
    let Settled::Goes(reason) = settled(&moved(), Holder::There) else {
        unreachable!()
    };
    assert!(reason.contains("laptop"), "{reason}");
}

#[test]
fn a_record_waits_while_the_hub_cannot_say() {
    for operation in [import(), moved()] {
        let unknown = Holder::Unknown("the hub is offline".to_owned());
        let Settled::Waits(reason) = settled(&operation, unknown) else {
            panic!("{operation:?} does not wait");
        };
        assert!(reason.contains("the hub is offline"), "{reason}");
    }
}
