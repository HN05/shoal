use super::*;

const VMSTAT: &str = "\
allocstall_dma 0
allocstall_normal 3
allocstall_movable 4
workingset_refault_anon 10
workingset_refault_file 20
workingset_refault_anon_other 99
pgsteal_kswapd 40
pgsteal_direct 50
pgsteal_anon 30
pgsteal_file 70
pgscan_kswapd 100
pgscan_direct 5000
compact_stall 7
";

#[test]
fn the_machines_evictions_leave_out_control_groups_at_their_own_caps() {
    let page = rustix::param::page_size() as u64;
    let expected = Flow {
        evictions: 107,
        reclaimed: 40 * page,
        reclaimed_in_all: 100 * page,
        returned: 30 * page,
        compactions: 7,
    };
    assert_eq!(of_machine(VMSTAT), Some(expected));
}

#[test]
fn a_missing_count_gives_none_rather_than_zero() {
    for name in [
        "allocstall_",
        "workingset_refault_anon ",
        "pgscan_kswapd",
        "pgsteal_file",
    ] {
        let text: String = (VMSTAT.lines())
            .filter(|line| !line.starts_with(name))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_eq!(of_machine(&text), None, "{name}");
    }
}

#[test]
fn the_works_evictions_count_what_its_cap_throttled() {
    let group = tempfile::tempdir().unwrap();
    assert_eq!(of_work(group.path()), None);
    let events = |name, text| std::fs::write(group.path().join(name), text).unwrap();
    events("memory.events", "low 0\nhigh 90\nmax 9\n");
    events("memory.events.local", "low 0\nhigh 5\nmax 1\n");
    let stat = "workingset_refault_anon 1\nworkingset_refault_file 2\n\
                pgsteal_kswapd 1\npgsteal_direct 3\n";
    std::fs::write(group.path().join("memory.stat"), stat).unwrap();
    let flow = of_work(group.path()).unwrap();
    assert_eq!(flow.evictions, 6);
    let page = rustix::param::page_size() as u64;
    assert_eq!((flow.reclaimed, flow.returned), (4 * page, 3 * page));
}
