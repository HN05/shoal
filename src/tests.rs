#[cfg(target_os = "linux")]
#[test]
fn polling_a_host_keeps_memory_bounded() {
    const WARM_UP: usize = 200;
    const POLLS: usize = 2000;
    const GROWTH_LIMIT_KIB: u64 = 8 * 1024;

    let listing = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(listing.path(), zmx_list_output()).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let growth = runtime.block_on(async {
        for _ in 0..WARM_UP {
            poll_like_a_place_watcher(listing.path()).await;
        }
        let before = anonymous_kib();
        for _ in 0..POLLS {
            poll_like_a_place_watcher(listing.path()).await;
        }
        anonymous_kib().saturating_sub(before)
    });
    assert!(
        growth < GROWTH_LIMIT_KIB,
        "{POLLS} polls grew anonymous memory by {growth} KiB"
    );
}

#[cfg(target_os = "linux")]
fn zmx_list_output() -> String {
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
async fn poll_like_a_place_watcher(listing: &std::path::Path) {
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

#[cfg(all(target_os = "linux", target_env = "musl"))]
#[test]
fn sparse_large_allocations_release_their_neighbors() {
    unsafe extern "C" {
        fn mi_collect(force: bool);
    }

    const BLOCK_KIB: usize = 112;
    const BLOCKS: usize = 256;
    const STRIDE: usize = 16;
    let before = anonymous_kib();
    let blocks: Vec<_> = (0..BLOCKS).map(|_| vec![1_u8; BLOCK_KIB * 1024]).collect();
    let survivors: Vec<_> = blocks.into_iter().step_by(STRIDE).collect();
    unsafe { mi_collect(true) };
    let growth = anonymous_kib().saturating_sub(before);
    let live_kib = survivors.len() * BLOCK_KIB;
    assert!(
        growth < live_kib as u64 + 8192,
        "{live_kib} KiB of live blocks retained {growth} KiB"
    );
    std::hint::black_box(survivors);
}
