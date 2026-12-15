use super::*;

fn write_kills(group: &Path, kills: u64) {
    let events = format!("oom 1\noom_kill {kills}\n");
    std::fs::write(group.join("memory.events"), events).unwrap();
}

#[tokio::test]
async fn a_command_counts_the_kills_in_its_control_group_while_it_ran() {
    let group = tempfile::tempdir().unwrap();
    write_kills(group.path(), 2);
    let usage = (watch::channel(0).0, watch::channel(0).0);
    let watch = Watch::start_in(
        std::process::id(),
        Some(group.path().to_owned()),
        usage,
        (CurveReads::default(), Vec::new()),
    );
    write_kills(group.path(), 3);
    assert_eq!(watch.finish().memory.unwrap().oom_kills, 1);
}

#[tokio::test]
async fn a_command_in_no_readable_control_group_counts_no_kills() {
    let group = tempfile::tempdir().unwrap();
    let usage = (watch::channel(0).0, watch::channel(0).0);
    let watch = Watch::start_in(
        std::process::id(),
        Some(group.path().to_owned()),
        usage,
        (CurveReads::default(), Vec::new()),
    );
    write_kills(group.path(), 3);
    assert_eq!(watch.finish().memory.unwrap().oom_kills, 0);
}

/// Holds `self.0` bytes outside the run's tree, or fails to read.
struct Simulator(Option<u64>);

impl MemoryOutside for Simulator {
    fn read(&mut self) -> anyhow::Result<u64> {
        self.0.ok_or_else(|| anyhow::anyhow!("ps failed"))
    }
}

#[test]
fn a_run_holds_what_each_reader_outside_its_tree_reads() {
    let mut outside: Outside = vec![
        Box::new(Simulator(Some(1 << 30))),
        Box::new(Simulator(None)),
        Box::new(Simulator(Some(1 << 20))),
    ];
    assert_eq!(read_outside(&mut outside), (1 << 30) + (1 << 20));
}
