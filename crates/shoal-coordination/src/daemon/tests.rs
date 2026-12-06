use shoal_daemon_base::Absent;

use super::Queue;

#[test]
#[should_panic(expected = "Queue::queue_entries is absent")]
fn an_interface_a_test_does_not_supply_names_the_method_it_reached() {
    drop(Absent.queue_entries());
}
