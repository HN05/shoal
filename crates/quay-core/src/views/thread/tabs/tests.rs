use shoal_protocol::subscriptions::records::Record;

use super::tabs;
use crate::fixtures::{model_with, post, space, thread, workspace};

#[test]
fn a_space_lists_its_own_threads_oldest_first_with_those_that_wait() {
    let mut later = thread("w1", 1, 2, false, Vec::new());
    later.created_at = crate::fixtures::at(10);
    later.name = "Later".to_owned();
    let model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        space(workspace("w2", 2, "other", 0)),
        Record::Thread(Box::new(later)),
        Record::Thread(Box::new(thread(
            "w1",
            1,
            1,
            true,
            vec![post(1, "space", "Which?", 0)],
        ))),
        Record::Thread(Box::new(thread("w2", 2, 1, true, Vec::new()))),
    ]);
    let listed: Vec<_> = (tabs(&model, &"w1".into()).into_iter())
        .map(|tab| (tab.number, tab.title, tab.waits))
        .collect();
    assert_eq!(
        listed,
        [
            ("1.1".to_owned(), "Which layout?".to_owned(), true),
            ("1.2".to_owned(), "Later".to_owned(), false),
        ]
    );
}
