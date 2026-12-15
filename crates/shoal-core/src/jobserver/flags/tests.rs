use super::*;

#[test]
fn inherited_make_flags_keep_all_but_their_job_options() {
    let jobserver = "-j --jobserver-auth=3,3";
    let kept = with_jobserver(
        Some("n -j8 --jobserver-auth=fifo:/x -- CC=clang"),
        jobserver,
    );
    assert_eq!(kept, "n -j --jobserver-auth=3,3 -- CC=clang");
    assert_eq!(with_jobserver(None, jobserver), jobserver);
    let assignments_only = with_jobserver(Some("-- FOO=bar"), jobserver);
    assert_eq!(assignments_only, "-j --jobserver-auth=3,3 -- FOO=bar");
}

#[test]
fn make_variables_keep_job_options_in_their_values() {
    let jobserver = "-j --jobserver-auth=3,3";
    let inherited = r"n -I\ my\ dir -- BUILD_FLAGS=--release\ -j8";
    let kept = with_jobserver(Some(inherited), jobserver);
    let expected = r"n -I\ my\ dir -j --jobserver-auth=3,3 -- BUILD_FLAGS=--release\ -j8";
    assert_eq!(kept, expected);
}

#[test]
fn fifo_flags_name_only_a_path_clients_can_read() {
    let flags = fifo_flags(Path::new("/tmp/job/jobserver"));
    assert_eq!(
        flags.as_deref(),
        Some("-j --jobserver-auth=fifo:/tmp/job/jobserver")
    );
    assert_eq!(
        fifo_flags(Path::new("/Application Support/jobserver")),
        None
    );
}

#[test]
fn replacing_a_jobserver_removes_its_make_conditional() {
    let inherited = |name: &str| (name == "GNUMAKEFLAGS").then(|| OsString::from("-k"));
    let old = environment(&Command::new("sh"), Path::new("/tmp/old"), 3, inherited);
    let new = environment(&Command::new("sh"), Path::new("/tmp/new"), 4, |name| {
        old.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    });
    assert_eq!(
        new,
        environment(&Command::new("sh"), Path::new("/tmp/new"), 4, inherited)
    );
    let gnu = new[2].1.to_str().unwrap();
    assert!(gnu.starts_with("-k"), "{gnu}");
}

#[test]
fn unreadable_paths_keep_descriptor_access() {
    let (make, cargo) = job_options(&Command::new("sh"), Path::new("/tmp/a b"), 7);
    assert_eq!(make, "-j --jobserver-fds=7,7 --jobserver-auth=7,7");
    assert_eq!(cargo, make);
}

#[test]
fn make_metacharacters_stay_out_of_makeflags() {
    let (make, cargo) = job_options(&Command::new("sh"), Path::new("/tmp/$x"), 7);
    assert_eq!(make, "-j --jobserver-fds=7,7 --jobserver-auth=7,7");
    assert_eq!(cargo, "-j --jobserver-auth=fifo:/tmp/$x");
}

#[test]
fn make_can_select_the_fifo_and_cargo_names_it_directly() {
    let (make, cargo) = job_options(&Command::new("sh"), Path::new("/tmp/job"), 7);
    assert!(
        make.starts_with("-j --jobserver-fds=7,7 --jobserver-auth=7,7 "),
        "{make}"
    );
    assert!(make.contains(" --jobserver-auth=fifo:/tmp/job "), "{make}");
    assert_eq!(cargo, "-j --jobserver-auth=fifo:/tmp/job");
}

#[test]
fn direct_cargo_forwards_descriptors_to_build_scripts() {
    let (make, cargo) = job_options(&Command::new("/usr/bin/cargo"), Path::new("/tmp/job"), 7);
    assert_eq!(cargo, "-j --jobserver-fds=7,7 --jobserver-auth=7,7");
    assert_eq!(make, cargo);
}

#[test]
fn scripts_that_may_close_descriptors_keep_fifo_access() {
    for script in [
        "python3 build.py",
        "cargo fmt && python3 build.py",
        r#"exec "$tool" build"#,
    ] {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let (_, cargo) = job_options(&command, Path::new("/tmp/job"), 7);
        assert_eq!(cargo, "-j --jobserver-auth=fifo:/tmp/job", "{script}");
    }
}

#[test]
fn make_recognizes_the_fifo_only_when_the_descriptor_survives() {
    use super::super::Jobserver;
    use std::os::fd::AsRawFd;

    let jobs = Jobserver::create().unwrap();
    let fd = jobs.fifo.for_clients.as_raw_fd();
    let check = descriptor_match(&jobs.fifo.place.path(), fd);
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("Makefile"),
        format!("inherited := $(if {check},yes,no)\nall:\n\t@echo $(inherited) > result\n"),
    )
    .unwrap();
    for (pass, expected) in [(true, "yes"), (false, "no")] {
        let mut make = Command::new("make");
        make.current_dir(root.path())
            .env_remove("MAKEFLAGS")
            .env_remove("GNUMAKEFLAGS")
            .env_remove("MFLAGS");
        if pass {
            jobs.pass_to(&mut make);
        }
        assert!(make.status().unwrap().success(), "{check}");
        let result = std::fs::read_to_string(root.path().join("result")).unwrap();
        assert_eq!(result.trim(), expected, "{check}");
    }
}
