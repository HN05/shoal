use shoal_protocol::subscriptions::{catch_up::Delivery, cursors::LogId, records::RecordKey};
use shoal_protocol::{change_log::Sequence, subscriptions::changes::Member};

use super::*;
use crate::{
    replica::{
        forget, take_delivery,
        tests::{NOW, age_rows, laptop, repository, snapshot},
    },
    space_outlines::tests::workspace,
    test_support::{with_machines, write},
};

/// The view the laptop pushes to a hub at `tx`.
struct View<'tx, 'db> {
    tx: &'tx Write<'db>,
    log: LogId,
    sequence: i64,
}

impl<'tx, 'db> View<'tx, 'db> {
    fn of(tx: &'tx Write<'db>, members: Vec<Member>) -> Self {
        let (log, sequence) = (LogId::generate(), 1);
        take_delivery(tx, snapshot(&log, sequence, members), NOW).unwrap();
        Self { tx, log, sequence }
    }

    fn change(&mut self, changes: Vec<Change>) {
        let after = Sequence::new(self.sequence);
        self.sequence += 1;
        let cursor = snapshot(&self.log, self.sequence, Vec::new());
        let batch = Delivery::Batch {
            after,
            cursor: cursor.cursor().clone(),
            changes,
        };
        take_delivery(self.tx, batch, NOW).unwrap();
    }

    /// Each outline as its space, branch and repository.
    fn outlined(&self) -> Vec<(String, String, String)> {
        outlined(self.tx)
    }
}

fn outlined(tx: &Write<'_>) -> Vec<(String, String, String)> {
    (of(&tx.state(), &laptop()))
        .map(|stored| {
            let space = &stored.space;
            let branch = space.worktree.as_ref().and_then(|it| it.branch.as_ref());
            let repository = space.repository.as_ref();
            (
                space.id.to_string(),
                branch.map(ToString::to_string).unwrap_or_default(),
                repository.map(|it| it.name.clone()).unwrap_or_default(),
            )
        })
        .collect()
}

fn outlines(spaces: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    let owned = |(id, branch, repository): &(&str, &str, &str)| {
        ((*id).into(), (*branch).into(), (*repository).into())
    };
    spaces.iter().map(owned).collect()
}

fn put(member: Member) -> Change {
    Change::Put(Box::new(member))
}

fn hidden(id: &str) -> Member {
    let mut member = workspace(id, id);
    if let Record::Space(record) = &mut member.record {
        record.space.hidden = true;
    }
    member
}

#[test]
fn the_rows_outlines_follow_each_change_of_a_space_or_its_repository() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    let mut view = View::of(
        &tx,
        vec![
            repository("app", "app"),
            workspace("docs", "docs"),
            workspace("fix", "fix"),
            workspace("old", "old"),
            hidden("seed"),
        ],
    );
    let first = [
        ("docs", "docs", "app"),
        ("fix", "fix", "app"),
        ("old", "old", "app"),
    ];
    assert_eq!(view.outlined(), outlines(&first));

    view.change(vec![put(workspace("fix", "fix-login"))]);
    let moved = [first[0], ("fix", "fix-login", "app"), first[2]];
    assert_eq!(view.outlined(), outlines(&moved));

    view.change(vec![put(repository("app", "renamed"))]);
    let renamed = moved.map(|(id, branch, _)| (id, branch, "renamed"));
    assert_eq!(view.outlined(), outlines(&renamed));

    let old = RecordKey {
        kind: RecordKind::Space,
        id: "old".to_owned(),
    };
    view.change(vec![Change::Remove(old), put(hidden("docs"))]);
    assert_eq!(view.outlined(), outlines(&renamed[1..2]));
}

#[test]
fn a_machine_s_outlines_outlive_an_update_until_its_snapshot_and_go_with_its_rows() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    View::of(
        &tx,
        vec![workspace("docs", "docs"), workspace("fix", "fix")],
    );
    assert_eq!(unreadable(&tx.state()).count(), 0);

    age_rows(&tx, &[laptop()]);

    let left: Vec<Outlined> = unreadable(&tx.state()).collect();
    let [left] = &left[..] else {
        panic!("{left:?}");
    };
    let spaces: Vec<&str> = left.spaces.iter().map(|space| space.id.as_str()).collect();
    assert_eq!((&left.machine, left.last_current), (&laptop(), NOW));
    assert_eq!(spaces, ["docs", "fix"]);

    let view = View::of(&tx, vec![workspace("fix", "fix")]);
    assert_eq!(unreadable(&tx.state()).count(), 0);
    assert_eq!(view.outlined(), outlines(&[("fix", "fix", "")]));

    forget(&tx, &laptop());
    tx.commit().unwrap();
    let tx = write(&mut db).unwrap();
    assert_eq!(outlined(&tx), []);
}
