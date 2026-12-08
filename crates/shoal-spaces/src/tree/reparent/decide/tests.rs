use super::{Change, Hold, Placement, decide};
use shoal_ids::space_ids::SpaceId;

fn placement(current: Option<&SpaceId>, wanted: Option<&SpaceId>, holds: &[Hold]) -> Placement {
    Placement {
        machine_work: false,
        current: current.cloned(),
        wanted: wanted.cloned(),
        wanted_exists: true,
        holds: holds.to_vec(),
    }
}

#[test]
fn a_space_below_the_parent_asked_for_stays_whatever_holds_it() {
    let parent = SpaceId::generate();
    for wanted in [Some(&parent), None] {
        let held = placement(wanted, wanted, &[Hold::Removal, Hold::Move]);
        assert_eq!(decide(&held).ok(), Some(Change::Unchanged));
    }
}

#[test]
fn a_free_space_moves_below_another_parent_or_to_the_top_level() {
    let (old, new) = (SpaceId::generate(), SpaceId::generate());
    let moves = [
        (Some(&old), Some(&new)),
        (Some(&old), None),
        (None, Some(&new)),
    ];
    for (current, wanted) in moves {
        let free = placement(current, wanted, &[]);
        assert_eq!(decide(&free).ok(), Some(Change::Reparent));
    }
}

#[test]
fn a_removal_or_a_move_that_holds_a_party_refuses_the_change() {
    let (old, new) = (SpaceId::generate(), SpaceId::generate());
    for (hold, named) in [(Hold::Removal, "removal"), (Hold::Move, "move")] {
        let held = placement(Some(&old), Some(&new), &[hold]);
        let refusal = decide(&held)
            .expect_err("a held party refuses it")
            .to_string();
        assert!(refusal.contains(named), "{refusal}");
    }
}

#[test]
fn a_parent_gone_since_the_request_found_it_refuses_the_change() {
    let (old, new) = (SpaceId::generate(), SpaceId::generate());
    let gone = Placement {
        wanted_exists: false,
        ..placement(Some(&old), Some(&new), &[])
    };

    let refusal = decide(&gone)
        .expect_err("a gone parent takes nothing")
        .to_string();

    assert!(refusal.contains("no longer exists"), "{refusal}");
}

#[test]
fn the_machine_s_own_work_never_moves() {
    let (old, new) = (SpaceId::generate(), SpaceId::generate());
    for wanted in [Some(&new), None, Some(&old)] {
        let work = Placement {
            machine_work: true,
            ..placement(Some(&old), wanted, &[])
        };

        let refusal = decide(&work).expect_err("machine work stays").to_string();

        assert!(refusal.contains("machine's own work"), "{refusal}");
    }
}
