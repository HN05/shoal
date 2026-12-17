use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadNumber;

use super::thread_alone;

#[test]
fn a_thread_hold_refuses_a_space_beside_its_thread() {
    let thread: ThreadNumber = "t2".parse().unwrap();
    let space: SpaceSelector = "s3".parse().unwrap();
    let refused = thread_alone(Some(&space), thread).unwrap_err().to_string();
    assert!(refused.contains("s3/t2"), "{refused}");
    assert_eq!(thread_alone(None, thread).unwrap(), thread);
}
