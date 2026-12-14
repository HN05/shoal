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
    assert_eq!(
        simulators(&listing()),
        BTreeMap::from([
            (CLONE.to_owned(), (30000 + 400000 + 100000) * 1024),
            (DEVICE.to_owned(), (20000 + 300000) * 1024),
        ])
    );
}

#[test]
fn a_launchd_sim_without_a_device_folder_names_no_simulator() {
    let listing = format!(
        "  500     1  20000 {RUNTIME}/sbin/launchd_sim\n  9 1 10 launchd_sim /tmp/Devices/"
    );
    assert!(simulators(&listing).is_empty(), "{listing}");
}
