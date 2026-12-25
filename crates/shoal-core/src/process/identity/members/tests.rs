use super::super::{
    marks::{Evidence, Marks, Observed},
    owners::Owners,
    tests::{inventory, observed, unique},
};
use shoal_ids::space_ids::SpaceId;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
struct Memory {
    owners: Owners,
    spaces: Owners<SpaceId>,
}

impl Memory {
    /// The members an inventory of `observed` finds of `ids`, where the
    /// processes `servers` serve terminals.
    fn members<const N: usize>(
        &self,
        ids: &[&str],
        servers: &[u32],
        observed: [(u32, Observed); N],
    ) -> BTreeMap<u32, String> {
        let ids: HashSet<SpaceId> = ids.iter().copied().map(SpaceId::from).collect();
        inventory(&self.owners, observed)
            .members(&ids, &self.spaces, |pid| servers.contains(&pid))
            .into_iter()
            .map(|(pid, space)| (pid, space.to_string()))
            .collect()
    }
}

fn space(id: &str) -> Evidence {
    Evidence::Marked(Marks {
        space: Some(id.into()),
        ..Marks::default()
    })
}

fn of<const N: usize>(members: [(u32, &str); N]) -> BTreeMap<u32, String> {
    (members.into_iter())
        .map(|(pid, space)| (pid, space.to_owned()))
        .collect()
}

#[test]
fn what_a_space_s_process_starts_is_its_member_whatever_its_environment() {
    use Evidence::{Hidden, Unmarked};
    let members = Memory::default().members(
        &["a", "b"],
        &[],
        [
            observed(10, 9, false, space("a")),
            // A test's daemon, started with a cleared environment...
            observed(11, 10, false, Unmarked),
            // ...whose own spaces this daemon does not know...
            observed(12, 11, false, space("inner")),
            observed(13, 12, false, Hidden),
            // ...unless they are its own.
            observed(20, 11, false, space("b")),
            observed(21, 20, false, Unmarked),
            observed(30, 1, false, Unmarked),
            observed(31, 30, false, Unmarked),
        ],
    );
    assert_eq!(
        members,
        of([
            (10, "a"),
            (11, "a"),
            (12, "a"),
            (13, "a"),
            (20, "b"),
            (21, "b")
        ])
    );
}

#[test]
fn neither_a_terminal_server_nor_what_it_runs_is_a_member_by_descent() {
    use Evidence::Unmarked;
    let members = Memory::default().members(
        &["a"],
        &[11, 14],
        [
            observed(10, 9, false, space("a")),
            observed(11, 10, false, Unmarked),
            observed(12, 11, false, Unmarked),
            observed(13, 11, false, space("a")),
            observed(14, 10, false, space("a")),
            observed(15, 14, false, Unmarked),
        ],
    );
    assert_eq!(members, of([(10, "a"), (13, "a"), (14, "a"), (15, "a")]));
}

#[test]
fn an_adopted_member_stays_one_in_later_inventories() {
    use Evidence::Unmarked;
    let memory = Memory::default();
    let first = memory.members(
        &["a"],
        &[],
        [
            unique(observed(10, 9, false, space("a")), 100, 90),
            unique(observed(11, 10, false, Unmarked), 101, 100),
            unique(observed(12, 11, false, Unmarked), 102, 101),
        ],
    );
    assert_eq!(first, of([(10, "a"), (11, "a"), (12, "a")]));
    // Its parent exited, and exec gave it launchd's unique ID as its parent's.
    let adopted = || unique(observed(11, 1, true, Unmarked), 101, 1);
    let later = memory.members(
        &["a"],
        &[],
        [
            adopted(),
            unique(observed(12, 11, false, Unmarked), 102, 101),
            // Forked just before its parent exited, it still names it.
            unique(observed(13, 1, true, Unmarked), 103, 100),
            unique(observed(14, 1, true, Unmarked), 104, 999),
        ],
    );
    assert_eq!(later, of([(11, "a"), (12, "a"), (13, "a")]));
    let removed = memory.members(&["b"], &[], [adopted()]);
    assert_eq!(removed, of([]));
}

#[test]
fn a_process_reusing_an_exited_member_s_pid_is_no_member() {
    use Evidence::Unmarked;
    let memory = Memory::default();
    memory.members(
        &["a"],
        &[],
        [unique(observed(10, 9, false, space("a")), 100, 90)],
    );
    let later = memory.members(
        &["a"],
        &[],
        [
            unique(observed(10, 9, false, Unmarked), 110, 90),
            // The member's child, listed only after its parent exited.
            unique(observed(12, 10, false, Unmarked), 102, 100),
            unique(observed(13, 10, false, Unmarked), 113, 110),
        ],
    );
    assert_eq!(later, of([(12, "a")]));
}

#[test]
fn an_owner_that_cannot_be_told_leaves_what_it_started_unclaimed() {
    use Evidence::{Elevated, Hidden, Unmarked, Unreadable};
    let members = Memory::default().members(
        &["a"],
        &[],
        [
            observed(10, 9, false, space("a")),
            observed(11, 10, false, Unreadable),
            observed(12, 11, false, Unmarked),
            // A setuid program tells nothing, but its parent does.
            observed(20, 10, false, Elevated),
            observed(21, 20, false, Hidden),
            observed(22, 20, false, Unmarked),
        ],
    );
    assert_eq!(members, of([(10, "a"), (21, "a"), (22, "a")]));
}

#[test]
fn a_process_tied_by_its_marker_and_its_parent_counts_once() {
    use Evidence::Unmarked;
    let members = Memory::default().members(
        &["a", "b"],
        &[],
        [
            observed(10, 9, false, space("a")),
            observed(11, 10, false, space("a")),
            observed(12, 11, false, space("b")),
            observed(13, 12, false, Unmarked),
        ],
    );
    assert_eq!(members, of([(10, "a"), (11, "a"), (12, "b"), (13, "b")]));
}
