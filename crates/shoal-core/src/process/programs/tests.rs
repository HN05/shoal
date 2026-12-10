use std::path::Path;

use super::*;

#[test]
fn a_program_is_named_by_its_executable_s_file_name() {
    assert_eq!(
        program(Path::new("/usr/bin/rustc")).as_deref(),
        Some("rustc")
    );
    let replaced = Path::new("/home/me/.cargo/bin/cargo (deleted)");
    assert_eq!(program(replaced).as_deref(), Some("cargo"));
    assert_eq!(program(Path::new("/")), None);
}

#[test]
fn processes_count_under_their_program_and_ended_ones_under_none() {
    let own = std::process::id();
    let mut child = std::process::Command::new("sh").spawn().unwrap();
    let ended = child.id();
    child.kill().unwrap();
    child.wait().unwrap();
    let counted = programs([own, own, ended]);
    let name = program(&std::env::current_exe().unwrap()).unwrap();
    assert_eq!(counted, BTreeMap::from([(name, 2)]));
}
