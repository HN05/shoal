use super::*;

const RUNTIME: &str = "/Library/Developer/CoreSimulator/Volumes/iOS_22A3351/Library/Developer/CoreSimulator/Profiles/Runtimes/iOS 18.0.simruntime/Contents/Resources/RuntimeRoot";
const CLONE: &str = "6A0E1C42-1B5D-4A0B-9F8E-3C2D1E0F9A8B";
const DEVICE: &str = "0F3A9B7C-5D4E-4F21-8A6B-7C9D0E1F2A3B";

/// A listing as `ps` prints it with [`LISTING`]: a device the user booted,
/// a test clone, the processes of each, and others.
fn listing() -> String {
    [
        "    1     0  12000 /sbin/launchd".to_owned(),
        format!("  500     1  20000 {RUNTIME}/sbin/launchd_sim /Users/me/Library/Developer/CoreSimulator/Devices/{DEVICE}/data/var/run/launchd_bootstrap.plist"),
        format!("  501   500 300000 {RUNTIME}/usr/libexec/backboardd"),
        format!("  600     1  30000 {RUNTIME}/sbin/launchd_sim /Users/me/Library/Developer/XCTestDevices/{CLONE}/data/var/run/launchd_bootstrap.plist"),
        format!("  601   600 400000 {RUNTIME}/System/Library/CoreServices/SpringBoard.app/SpringBoard"),
        "  602   601 100000 /Users/me/Library/Developer/XCTestDevices/x/AppTests-Runner".to_owned(),
        "  700     1  50000 /usr/bin/xcodebuild test -scheme App -destination launchd_simulated".to_owned(),
    ]
    .join("\n")
}

#[test]
fn each_simulator_holds_its_launchd_sims_tree() {
    let pids = |members: &Vec<Member>| {
        let mut pids: Vec<_> = members.iter().map(|member| member.pid).collect();
        pids.sort_unstable();
        pids
    };
    let booted = simulators(&listing());
    let found: BTreeMap<_, _> = booted
        .iter()
        .map(|(device, members)| (device.as_str(), pids(members)))
        .collect();
    assert_eq!(
        found,
        BTreeMap::from([(CLONE, vec![600, 601, 602]), (DEVICE, vec![500, 501])])
    );
}

#[test]
fn a_simulator_holds_each_process_s_footprint_else_its_resident_size() {
    let booted = simulators(&listing());
    // The footprint counts compressed and swapped pages; process 602 ended
    // since `ps` listed it.
    let footprint = |pid: u32| (pid != 602).then_some(u64::from(pid) << 20);
    assert_eq!(
        held(&booted[CLONE], footprint),
        (600 << 20) + (601 << 20) + 100000 * 1024
    );
}

#[test]
fn a_launchd_sim_without_a_device_folder_names_no_simulator() {
    let listing = format!(
        "  500     1  20000 {RUNTIME}/sbin/launchd_sim\n  9 1 10 launchd_sim /tmp/Devices/"
    );
    assert!(simulators(&listing).is_empty(), "{listing}");
}
