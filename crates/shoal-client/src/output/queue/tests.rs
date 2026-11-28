use super::*;

#[test]
fn a_command_waiting_for_memory_names_whose_runs_estimated_it() {
    let estimate = CommandEstimate {
        memory: 4 << 30,
        source: EstimateSource::Family,
    };
    let memory = HeldBy::Memory {
        needed: 4 << 30,
        left: 1 << 30,
    };
    assert_eq!(
        command_held_label(&memory, Some(&estimate)),
        "memory: needs 4.0 GiB, 1.0 GiB left; estimated from its family's runs"
    );
    assert_eq!(
        command_held_label(&memory, None),
        "memory: needs 4.0 GiB, 1.0 GiB left"
    );
    assert_eq!(
        command_held_label(&HeldBy::Disk, Some(&estimate)),
        "low disk space"
    );
}
