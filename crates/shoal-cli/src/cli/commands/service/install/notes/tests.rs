use std::path::Path;

use super::*;

#[test]
fn an_installed_default_host_needs_no_note() {
    let hosts = TerminalHosts {
        installed: vec![HostName::Herdr, HostName::Zmx],
        default: Some(HostName::Zmx),
    };
    assert_eq!(hosts.missing_default(Path::new("config.toml")), None);
}

#[test]
fn a_missing_default_host_names_an_installed_one() {
    let hosts = TerminalHosts {
        installed: vec![HostName::Herdr],
        default: Some(HostName::Zmx),
    };
    let note = hosts
        .missing_default(Path::new("config.toml"))
        .unwrap_or_default();
    assert!(note.contains("\"herdr\""), "{note}");
}

#[test]
fn no_installed_host_suggests_installing_the_default() {
    let hosts = TerminalHosts {
        installed: Vec::new(),
        default: Some(HostName::Zmx),
    };
    let note = hosts
        .missing_default(Path::new("config.toml"))
        .unwrap_or_default();
    assert!(note.contains("zmx"), "{note}");
    // No installed host to suggest instead.
    assert!(!note.contains("default_host = \""), "{note}");
}

fn default_settings() -> Effective {
    let config = crate::config::Config::default();
    config.resolve(&Default::default()).unwrap()
}

#[test]
fn a_path_without_agent_tools_is_named() {
    let empty = tempfile::tempdir().unwrap();
    let path = empty.path().display().to_string();
    let tools = AgentTools::find(&default_settings(), path.clone());
    assert!(tools.found.is_empty(), "{:?}", tools.found);
    let note = tools.missing().unwrap_or_default();
    assert!(note.contains(&path), "{note}");
}

#[test]
fn an_agent_tool_on_the_path_needs_no_note() {
    let bin = tempfile::tempdir().unwrap();
    let claude = bin.path().join("claude");
    std::fs::write(&claude, "#!/bin/sh\n").unwrap();
    let mut permissions = std::fs::metadata(&claude).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&claude, permissions).unwrap();
    let tools = AgentTools::find(&default_settings(), bin.path().display().to_string());
    assert!(
        tools.found.iter().any(|agent| agent == "claude"),
        "{:?}",
        tools.found
    );
    assert_eq!(tools.missing(), None);
}
