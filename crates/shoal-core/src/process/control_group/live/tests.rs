use super::*;

/// A group's `memory.stat` with `anon` bytes of its processes and the
/// active and inactive page cache it holds.
fn stat(anon: u64, active: u64, inactive: u64) -> String {
    format!("anon {anon}\ninactive_file {inactive}\nactive_file {active}\n")
}

/// A group at `path` that holds `anon` bytes and the given page cache.
fn group(path: &Path, anon: u64, active: u64, inactive: u64) -> PathBuf {
    std::fs::create_dir_all(path).unwrap();
    let current = anon + active + inactive;
    std::fs::write(path.join("memory.current"), format!("{current}\n")).unwrap();
    std::fs::write(path.join("memory.stat"), stat(anon, active, inactive)).unwrap();
    path.to_owned()
}

#[test]
fn a_slice_leaves_out_the_active_cache_of_scopes_that_ended() {
    let root = tempfile::tempdir().unwrap();
    // The slice holds a live scope's 1000 bytes, and 6000 of active cache
    // that an ended scope left to the tier slice.
    let slice = group(&root.path().join("work.slice"), 1000, 6000, 3000);
    group(&slice.join("task.slice"), 1000, 6000, 3000);
    group(&slice.join("task.slice/shoal-s1-2.scope"), 1000, 0, 0);
    assert_eq!(live_working_set(&slice).unwrap(), Some(1000));
}

#[test]
fn a_slice_counts_the_active_cache_its_live_scopes_hold() {
    let root = tempfile::tempdir().unwrap();
    let slice = group(&root.path().join("work.slice"), 1500, 6000, 3000);
    group(&slice.join("task.slice"), 1000, 6000, 3000);
    group(&slice.join("task.slice/shoal-s1-2.scope"), 1000, 2500, 1000);
    // An agent's scope in another slice holds cache of its own.
    group(&slice.join("agent.slice/shoal-s3-1.scope"), 500, 1500, 0);
    assert_eq!(live_working_set(&slice).unwrap(), Some(1500 + 2500 + 1500));
    let gone = root.path().join("gone.slice");
    assert_eq!(live_working_set(&gone).unwrap(), None);
}

#[test]
fn a_slice_leaves_out_the_swap_of_groups_that_ended() {
    let root = tempfile::tempdir().unwrap();
    // A live scope swapped out 200 bytes. The 7000 the tier slice holds
    // beyond them are a tmpfs file's that an ended scope wrote.
    let slice = group(&root.path().join("work.slice"), 1000, 0, 0);
    swapped(&slice, 7200);
    let tier = group(&slice.join("task.slice"), 1000, 0, 0);
    swapped(&tier, 7200);
    let scope = group(&tier.join("shoal-s1-2.scope"), 1000, 0, 0);
    swapped(&scope, 200);
    assert_eq!(live_working_set(&slice).unwrap(), Some(1000 + 200));
}

fn swapped(group: &Path, bytes: u64) {
    std::fs::write(group.join("memory.swap.current"), format!("{bytes}\n")).unwrap();
}
