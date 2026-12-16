use super::*;
use FifoUse::{Ignored, Read, Unknown};

#[test]
fn a_step_ignores_the_fifo_only_where_each_of_its_reads_did() {
    assert_eq!(Ignored.and(Ignored), Ignored);
    assert_eq!(Ignored.and(Unknown), Unknown);
    assert_eq!(Unknown.and(Read), Read);
}

#[test]
fn a_run_ignores_the_fifo_where_a_step_did_and_none_read_it() {
    assert_eq!(FifoUse::of_run([Unknown, Ignored, Unknown]), Ignored);
    assert_eq!(FifoUse::of_run([Ignored, Read]), Read);
    assert_eq!(FifoUse::of_run([Unknown]), Unknown);
    assert_eq!(FifoUse::of_run([]), Unknown);
}
