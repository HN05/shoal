use super::*;

#[test]
fn a_space_stays_marked_until_its_last_mark_drops() {
    let (marks, id) = (SpaceMarks::default(), SpaceId::from("space"));
    let first = marks.mark(&id);
    drop(marks.mark(&id));
    let with_one_left = marks.contains(&id);

    drop(first);

    assert_eq!((with_one_left, marks.contains(&id)), (true, false));
}
