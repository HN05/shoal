use super::*;
use crate::execution::pause_progress::Freed;

const SECOND: Duration = Duration::from_secs(1);

fn write_scope(scope: &std::path::Path, kills: u64, held: u64) {
    let cache = 1 << 30;
    let files = [
        ("memory.events", format!("oom 1\noom_kill {kills}\n")),
        ("memory.current", format!("{}\n", held + cache)),
        (
            "memory.stat",
            format!("anon {held}\nfile {cache}\ninactive_file {cache}\n"),
        ),
    ];
    let cpu = ("cpu.stat", format!("usage_usec {}\n", held / 1000));
    let processes = ("cgroup.procs", format!("{}\n", std::process::id()));
    for (name, text) in files.into_iter().chain([cpu, processes]) {
        std::fs::write(scope.join(name), text).unwrap();
    }
}

#[test]
fn a_scope_keeps_its_highest_reading_and_its_last_count_once_gone() {
    let scope = tempfile::tempdir().unwrap();
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        ..Read::default()
    };
    write_scope(scope.path(), 0, 3 << 30);
    assert!(read.update(SECOND));
    write_scope(scope.path(), 2, 1 << 30);
    assert!(read.update(SECOND));
    assert_eq!(
        read.memory,
        ScopeMemory {
            oom_kills: 2,
            peak: 3 << 30
        }
    );
    // The scope goes with its last process; what was read stays.
    let gone = scope.path().to_owned();
    drop(scope);
    assert!(!gone.exists());
    assert!(!read.update(SECOND));
    assert_eq!(read.memory.oom_kills, 2);
}

#[test]
fn a_scope_gone_with_its_kill_adds_it_to_the_kills_read_before() {
    let scope = tempfile::tempdir().unwrap();
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        ..Read::default()
    };
    write_scope(scope.path(), 2, 1 << 30);
    assert!(read.update(SECOND));
    read.slice_kills = Some(5);
    drop(scope);
    // Another end, or a slice that counted nothing new, names no kill.
    read.last(1, SECOND, || Some(6));
    read.last(KILLED, SECOND, || Some(5));
    assert_eq!(read.memory.oom_kills, 2);
    // The slice counted a third kill after the scope's last read.
    read.last(KILLED, SECOND, || Some(6));
    assert_eq!(read.memory.oom_kills, 3);
}

#[test]
fn a_command_killed_before_its_scope_is_found_records_the_kill() {
    let mut read = Read {
        slice_kills: Some(5),
        ..Read::default()
    };
    read.last(KILLED, SECOND, || Some(5));
    assert_eq!(read.recorded(), None);
    read.last(KILLED, SECOND, || Some(6));
    assert_eq!(
        read.recorded(),
        Some(ScopeMemory {
            oom_kills: 1,
            peak: 0
        })
    );
}

fn steps(read: &Read) -> Vec<Option<(u64, Option<u32>)>> {
    (read.curve.curve().steps().iter())
        .map(|step| step.as_ref().map(|step| (step.memory, step.millicores)))
        .collect()
}

#[test]
fn a_scope_s_reads_make_its_curve() {
    let scope = tempfile::tempdir().unwrap();
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        ..Read::default()
    };
    // Its CPU time reaches 2 seconds by the first read and 3 by the next.
    write_scope(scope.path(), 0, 2_000_000_000);
    read.update(SECOND * 4);
    write_scope(scope.path(), 0, 3_000_000_000);
    read.update(SECOND * 12);
    assert_eq!(
        steps(&read),
        [
            Some((2_000_000_000, Some(500))),
            None,
            Some((3_000_000_000, Some(125)))
        ]
    );
}

#[test]
fn a_scope_s_curve_counts_the_programs_in_it() {
    let scope = tempfile::tempdir().unwrap();
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        ..Read::default()
    };
    write_scope(scope.path(), 0, 1_000_000_000);
    read.update(SECOND);
    let curve = read.curve.curve();
    let step = curve.steps()[0].as_ref().unwrap();
    let test = std::env::current_exe().unwrap();
    let test = test.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(step.programs, [(test, 1)].into());
}

#[test]
fn a_paused_scope_s_curve_holds_no_reading_while_paused() {
    let scope = tempfile::tempdir().unwrap();
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        ..Read::default()
    };
    write_scope(scope.path(), 0, 1_000_000_000);
    read.update(SECOND);
    // It used two more seconds of CPU before it froze, between two reads.
    std::fs::write(scope.path().join("cpu.stat"), "usage_usec 3000000\n").unwrap();
    read.paused = true;
    std::fs::write(
        scope.path().join("memory.stat"),
        "anon 0\nfile 0\ninactive_file 0\n",
    )
    .unwrap();
    std::fs::write(scope.path().join("memory.current"), "0\n").unwrap();
    read.update(SECOND * 9);
    // Resumed, it used the next second fully: what it used before its
    // pause counts over none of the paused time.
    read.paused = false;
    write_scope(scope.path(), 0, 4_000_000_000);
    read.update(SECOND * 10);
    assert_eq!(
        steps(&read),
        [
            Some((1_000_000_000, Some(1000))),
            None,
            Some((4_000_000_000, Some(1000)))
        ]
    );
}

#[test]
fn a_resumed_scope_s_curve_counts_its_cpu_from_the_resume() {
    let scope = tempfile::tempdir().unwrap();
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        paused: true,
        ..Read::default()
    };
    write_scope(scope.path(), 0, 1_000_000_000);
    read.update(SECOND * 10);
    // Resumed half a second after its last paused read, it used the half
    // second after the resume fully.
    let resumed_at = SECOND * 10 + SECOND / 2;
    let pausing = super::super::admission::Pausing::unheard();
    read.step((0, resumed_at), Some(None), (None, Some(&pausing)));
    write_scope(scope.path(), 0, 1_500_000_000);
    read.update(SECOND * 11);
    assert_eq!(steps(&read)[2], Some((1_500_000_000, Some(1000))));
}

#[test]
fn a_command_s_pause_can_free_only_what_it_holds_in_ram() {
    let mut read = Read {
        held: 6 << 30,
        swapped: 3 << 30,
        cached: 1 << 30,
        ..Read::default()
    };
    assert_eq!(read.in_ram(), 2 << 30);
    // A paused scope's reading leaves out what it swapped.
    read.paused = true;
    assert_eq!(read.in_ram(), 5 << 30);
}

#[tokio::test(start_paused = true)]
async fn a_thaw_before_the_reclaim_ends_reports_what_the_pause_freed_by_then() {
    let scope = tempfile::tempdir().unwrap();
    let (cut_short, mut cut) = watch::channel(None);
    let pausing = Pausing::cutting(cut_short);
    let mut read = Read {
        scope: Some(scope.path().to_owned()),
        paused: true,
        progress: Some(Progress::begin(4 << 30, 1 << 30)),
        ..Read::default()
    };
    tokio::time::advance(SECOND * 2).await;
    write_scope(scope.path(), 0, 3 << 30);
    assert!(read.update(SECOND * 2));
    assert!(read.pause(None, &pausing).is_none());
    let freed = Freed {
        held: 4 << 30,
        swapped: 1 << 30,
        freed: 1 << 30,
        took: SECOND * 2,
    };
    assert_eq!(*cut.borrow_and_update(), Some(freed));
    // A reclaim that ended took the progress with it.
    assert!(read.pause(None, &pausing).is_none());
    assert!(!cut.has_changed().unwrap());
}
