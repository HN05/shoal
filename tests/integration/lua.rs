use crate::support;

use support::printed;

#[test]
fn lua_path_installs_the_running_releases_library_in_its_state_directory() {
    let home = support::home::Home::new();

    let output = support::cli(home.path())
        .args(["--json", "lua", "path"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", printed(&output));
    let printed_path: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let runtime = std::path::PathBuf::from(printed_path["path"].as_str().unwrap());
    let release = env!("CARGO_PKG_VERSION");
    assert_eq!(runtime, home.path().join("state/lua").join(release));
    assert!(
        runtime.join("lua/shoal/init.lua").is_file(),
        "{}",
        runtime.display()
    );
    let package_path = printed_path["package_path"].as_str().unwrap();
    assert!(
        package_path.starts_with(&format!("{}/lua/?.lua;", runtime.display())),
        "{package_path}"
    );
}
