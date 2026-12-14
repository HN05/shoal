use super::PendingAssignment;

pub(super) fn assignments() -> Vec<PendingAssignment> {
    vec![PendingAssignment {
        space_id: "work".into(),
        item: "https://forge.example/team/repo/pulls/12".parse().unwrap(),
    }]
}
