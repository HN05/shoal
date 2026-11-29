use shoal_daemon_base::Absent;

use super::Reviews;

#[test]
#[should_panic(expected = "Reviews::answer_posts is absent")]
fn an_interface_a_test_does_not_supply_names_the_method_it_reached() {
    Absent.answer_posts();
}
