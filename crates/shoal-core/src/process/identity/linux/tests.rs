use super::*;

#[test]
fn a_hidden_or_exited_process_record_is_unavailable_not_an_error() {
    for errno in [Errno::NOENT, Errno::SRCH, Errno::ACCESS, Errno::PERM] {
        assert!(process_record_unavailable(&errno.into()), "{errno}");
    }
    assert!(!process_record_unavailable(&Errno::IO.into()));
    assert!(!process_record_unavailable(
        &std::io::ErrorKind::Other.into()
    ));
}

#[test]
fn the_listing_holds_this_users_processes_and_no_other_users() {
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();

    let listed = listed().unwrap();
    let _ = child.kill();
    let _ = child.wait();

    let runs = |pid: u32| {
        (listed.iter())
            .find(|process| process.pid == pid)
            .map(|process| process.runs)
    };
    assert_eq!(runs(child.id()), Some(Runs::AsUser));
    // Init and the kernel's threads, root's, unless the tests run as root.
    if !rustix::process::geteuid().is_root() {
        assert_eq!(runs(1), None);
        assert_eq!(runs(2), None);
    }
}

#[test]
fn a_proc_directory_s_owner_settles_only_a_user_other_than_root() {
    assert!(owner_runs_as(1000, 1000));
    assert!(!owner_runs_as(0, 1000));
    assert!(!owner_runs_as(1001, 1000));
    // Root owns the directories of other users' undumpable processes too.
    assert!(!owner_runs_as(0, 0));
}

#[test]
fn a_status_record_gives_the_effective_and_the_real_user() {
    let status = "Name:\tlogin\nUmask:\t0022\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n";

    assert_eq!(status_users(status).unwrap(), (0, 1000));
    assert!(status_users("Name:\tlogin\n").is_err());
    assert!(status_users("Uid:\t1000\n").is_err());
    let invalid = status_users("Uid:\t1000\t-1\t0\t0\n").unwrap_err();
    assert!(format!("{invalid:#}").contains(r#""-1""#), "{invalid:#}");
}

#[test]
fn empty_environment_waits_only_for_a_loading_image() {
    let stat = |flags: u64, env_end: u64| {
        let mut fields = vec![0; 50];
        fields[6] = flags;
        fields[48] = env_end;
        let fields: Vec<_> = fields.iter().map(u64::to_string).collect();
        Stat::parse(7, &format!("7 (odd) name) S {}", fields[1..].join(" ")))
    };
    assert!(matches!(stat_image(&stat(0, 0)).unwrap(), Image::Loading));
    assert!(matches!(
        stat_image(&stat(0, 4096)).unwrap(),
        Image::Settled
    ));
    assert!(matches!(stat_image(&stat(0x4, 0)).unwrap(), Image::Ended));
    assert!(matches!(
        stat_image(&stat(0x20_0000, 0)).unwrap(),
        Image::Ended
    ));
}

#[test]
fn a_command_line_splits_at_each_nul() {
    assert_eq!(
        split_command_line(b"sleep\x00300\0a b\0"),
        [b"sleep".to_vec(), b"300".to_vec(), b"a b".to_vec()]
    );
    assert_eq!(
        split_command_line(b"sh\0\0x\0"),
        [b"sh".to_vec(), Vec::new(), b"x".to_vec()]
    );
    // A process that rewrote its arguments may leave no terminating NUL.
    assert_eq!(
        split_command_line(b"nginx: worker"),
        [b"nginx: worker".to_vec()]
    );
    assert!(split_command_line(b"").is_empty());
}

#[test]
fn tty_nr_names_pseudo_terminals_and_consoles() {
    let tty_nr = |major: u32, minor: u32| (major << 8) | (minor & 0xff) | ((minor & !0xff) << 12);
    assert_eq!(
        terminal_device(tty_nr(136, 3)),
        Some(PathBuf::from("/dev/pts/3"))
    );
    assert_eq!(
        terminal_device(tty_nr(136, 300)),
        Some(PathBuf::from("/dev/pts/300"))
    );
    assert_eq!(
        terminal_device(tty_nr(137, 2)),
        Some(PathBuf::from("/dev/pts/258"))
    );
    assert_eq!(
        terminal_device(tty_nr(4, 1)),
        Some(PathBuf::from("/dev/tty1"))
    );
    assert_eq!(terminal_device(tty_nr(4, 64)), None);
    assert_eq!(terminal_device(tty_nr(5, 1)), None);
    assert_eq!(terminal_device(0), None);
}

#[test]
fn elapsed_time_counts_from_the_start_tick() {
    let uptime = Duration::from_secs(10);
    assert_eq!(
        elapsed_since(250, 100, uptime),
        Duration::from_millis(7_500)
    );
    assert_eq!(elapsed_since(2_000, 100, uptime), Duration::ZERO);
}

#[test]
fn an_undumpable_process_of_this_user_has_its_lineage() {
    use std::io::BufRead;
    // PR_SET_DUMPABLE is 4; the line printed after it says it took effect.
    let script = "import ctypes, time\n\
        ctypes.CDLL(None).prctl(4, 0, 0, 0, 0)\n\
        print('undumpable', flush=True)\n\
        time.sleep(60)";
    let mut child = std::process::Command::new("python3")
        .args(["-c", script])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let found = lineage(child.id());
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(line.trim(), "undumpable");
    assert!(
        found.unwrap().is_some(),
        "no lineage for process {}",
        child.id()
    );
}
