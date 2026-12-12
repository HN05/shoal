use shoal_protocol::time::UnixTime;

use super::*;

const CREATED_AT: UnixTime = UnixTime::from_seconds(1_796_480_509);

pub(super) fn member_operations() -> Vec<MemberOperationRecord> {
    let sends = crate::packages::sends_samples();
    let handing = crate::packages::handing_samples();
    let operation = |id, subject: &str, kind, state: &str, record| {
        let subject = SpaceId::from(subject.to_owned());
        StoredOperation::new(id, subject, kind, state, record, CREATED_AT)
    };
    vec![
        operation(
            1,
            "fix",
            MemberOperationKind::Package,
            "changed",
            MemberOperation::Package(sends[0].clone()),
        ),
        operation(
            2,
            "plan",
            MemberOperationKind::Package,
            "current",
            MemberOperation::Package(sends[1].clone()),
        ),
        operation(
            3,
            "talk",
            MemberOperationKind::Handover,
            "unconfirmed",
            MemberOperation::Handover(handing[0].clone()),
        )
        .claimed_by(7),
    ]
}

pub(super) fn directory_operations() -> Vec<DirectoryOperationRecord> {
    let kept = crate::packages::kept_samples();
    let states = ["kept", "handed_over", "kept"];
    (kept.into_iter().zip(states).enumerate())
        .map(|(at, (package, state))| {
            let subject = SpaceId::from(format!("space-{at}"));
            let kind = DirectoryOperationKind::Package;
            let record = DirectoryOperation::Package(package);
            let operation =
                StoredOperation::new(at as i64 + 1, subject, kind, state, record, CREATED_AT);
            match at {
                0 => operation.claimed_by(7),
                _ => operation,
            }
        })
        .collect()
}

pub(super) fn machine_operations() -> Vec<MachineOperationRecord> {
    let laptop = MemberId::from("laptop".to_owned());
    let ticket = |n: usize| {
        MachineOperation::MoveTicket(Ticket {
            ticket: format!("ticket-{n}").into(),
            space: format!("space-{n}").into(),
        })
    };
    let handovers = crate::packages::handover_samples();
    let operation = |id, kind, state: &str, record| {
        StoredOperation::new(id, laptop.clone(), kind, state, record, CREATED_AT)
    };
    vec![
        operation(1, MachineOperationKind::MoveTicket, "claimed", ticket(0)),
        operation(2, MachineOperationKind::MoveTicket, "fenced", ticket(1)),
        operation(
            3,
            MachineOperationKind::Handover,
            "claimed",
            MachineOperation::Handover(handovers[0].clone()),
        ),
        operation(
            4,
            MachineOperationKind::Handover,
            "released",
            MachineOperation::Handover(handovers[1].clone()),
        )
        .claimed_by(7),
        operation(
            5,
            MachineOperationKind::Handover,
            "released",
            MachineOperation::Handover(handovers[2].clone()),
        ),
    ]
}
