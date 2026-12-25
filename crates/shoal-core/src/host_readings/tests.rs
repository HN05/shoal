use super::*;
use crate::config::overload::Overload;

fn told_to_fix() -> Environment {
    [(TEST_FIXED_HOST, "1")].into_iter().collect()
}

#[test]
fn only_a_debug_build_told_to_leaves_the_machine_unread() {
    assert!(!HostReadings::inherited(&told_to_fix(), true).follows_machine());
    assert!(HostReadings::inherited(&told_to_fix(), false).follows_machine());
    assert!(HostReadings::inherited(&Environment::default(), true).follows_machine());
}

#[test]
fn a_fixed_host_holds_back_nothing_under_the_default_config() {
    let host = HostReadings::fixed();
    let settings = Overload::default();
    let memory = host.memory(&settings.memory_levels(), None, 0).unwrap();
    assert!(memory.pressure.safe && !memory.pressure.warning && !memory.pressure.past_stop());
    let free = host.available_bytes(Path::new("/missing")).unwrap();
    assert!(!host.lags_behind_starts());
    assert!(free >= settings.disk.reset_free_bytes());
    assert!(free >= settings.warning.disk_free_bytes());
}

#[test]
fn a_fixed_host_s_cores_read_idle() {
    let host = HostReadings::fixed();
    let before = host.cpu_ticks().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    let busy = host.cpu_ticks().unwrap().busy_percent_since(before);
    assert_eq!(busy, Some(0.0));
}

#[test]
fn clones_read_the_free_space_a_test_supplies() {
    let host = HostReadings::fixed();
    let daemon = host.clone();
    host.set_free_bytes(7);
    assert_eq!(daemon.available_bytes(Path::new("/")).unwrap(), 7);
}

#[test]
fn clones_read_the_memory_and_pause_room_a_test_supplies() {
    let host = HostReadings::fixed();
    let daemon = host.clone();
    let memory = Memory {
        total: 16 << 30,
        available: 6 << 30,
    };
    host.set_memory(memory);
    host.set_pause_room(4 << 30);
    let levels = Overload::default().memory_levels();
    assert_eq!(daemon.memory(&levels, None, 0).unwrap().memory, memory);
    assert_eq!(daemon.ram().unwrap(), 16 << 30);
    assert_eq!(daemon.pause_room(), 4 << 30);
}
