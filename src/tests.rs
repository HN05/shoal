/// A place watcher's poll: run a host's listing command on a multi-threaded
/// runtime and split its lines into fields, as reading `zmx list` does.
#[cfg(target_os = "linux")]
#[test]
fn polling_a_host_keeps_memory_bounded() {
    const WARM_UP: usize = 200;
    const POLLS: usize = 2000;
    const GROWTH_LIMIT_KIB: u64 = 8 * 1024;

    let listing = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(listing.path(), host_listing()).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let growth = runtime.block_on(async {
        for _ in 0..WARM_UP {
            poll(listing.path()).await;
        }
        let before = anonymous_kib();
        for _ in 0..POLLS {
            poll(listing.path()).await;
        }
        anonymous_kib().saturating_sub(before)
    });
    assert!(
        growth < GROWTH_LIMIT_KIB,
        "{POLLS} polls grew anonymous memory by {growth} KiB"
    );
}

/// Sessions as `zmx list` prints them: tab-separated `key=value` fields.
#[cfg(target_os = "linux")]
fn host_listing() -> String {
    (0..20)
        .map(|n| {
            format!(
                "  name=session-{n}\tpid={n}\tclients=1\tcreated=17959{n:05}\t\
                 cwd=file://host/home/user/workspace-{n}\tcmd=shoal internal session {n} \
                 claude --mode worker -- claude --append-system-prompt {}\t\
                 shoal.workspace=workspace-{n}\n",
                "prompt ".repeat(40)
            )
        })
        .collect()
}

#[cfg(target_os = "linux")]
async fn poll(listing: &std::path::Path) {
    let output = tokio::process::Command::new("cat")
        .arg(listing)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    let sessions: Vec<Vec<(String, String)>> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| {
            line.split('\t')
                .filter_map(|field| field.split_once('='))
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect()
        })
        .collect();
    assert!(!sessions.is_empty());
}

/// This process's anonymous memory, resident or swapped.
#[cfg(target_os = "linux")]
fn anonymous_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    ["RssAnon:", "VmSwap:"]
        .iter()
        .map(|key| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .and_then(|value| value.trim().trim_end_matches(" kB").parse::<u64>().ok())
                .unwrap_or(0)
        })
        .sum()
}

/// SQLite and zstd allocate through libc's `malloc`. Zig's libc, which the
/// release links, keeps every slot it frees, so `malloc` must be mimalloc's.
#[cfg(target_env = "musl")]
#[test]
fn c_allocations_come_from_mimalloc() {
    unsafe extern "C" {
        fn mi_is_in_heap_region(pointer: *const core::ffi::c_void) -> bool;
    }
    let pointer = unsafe { libc::malloc(4096) };
    assert!(!pointer.is_null());
    let owned = unsafe { mi_is_in_heap_region(pointer) };
    unsafe { libc::free(pointer) };
    assert!(
        owned,
        "libc's malloc returned memory that mimalloc does not own"
    );
}
