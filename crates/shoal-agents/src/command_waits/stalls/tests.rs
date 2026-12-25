use super::*;

fn identity(pid: u32, birth: &str) -> Identity {
    Identity {
        pid,
        birth: birth.into(),
        unique: None,
    }
}

fn command(id: &str, space: &str, run: Run) -> AdmittedCommand {
    AdmittedCommand {
        id: id.into(),
        space: Some(space.into()),
        label: format!("shoal run {id}"),
        run,
        processes: None,
    }
}

fn read(processes: &[(&str, u32, &str, u64)]) -> Progress {
    let owned: Vec<(Command, Identity)> = (processes.iter())
        .map(|(command, pid, birth, _)| ((*command).into(), identity(*pid, birth)))
        .collect();
    let used: HashMap<u32, u64> = processes
        .iter()
        .map(|(_, pid, _, cpu)| (*pid, *cpu))
        .collect();
    Progress::read(&owned, |pid| used.get(&pid).copied())
}

fn ids(commands: &[&str]) -> HashSet<Command> {
    commands.iter().map(|id| (*id).into()).collect()
}

#[test]
fn a_command_whose_processes_used_cpu_time_or_started_used_cpu_time() {
    let before = read(&[
        ("lint", 10, "a", 500),
        ("test", 20, "b", 700),
        ("doctest", 30, "c", 9),
    ]);
    // Test's PID now names another process, which started since.
    let now = read(&[
        ("lint", 10, "a", 500),
        ("test", 20, "d", 1),
        ("doctest", 30, "c", 12),
    ]);
    let cpu = before.compare(&now);
    let measured = |command: &str| cpu.get(&Command::from(command)).copied();
    assert_eq!(measured("test"), Some(Cpu::Used));
    assert_eq!(measured("doctest"), Some(Cpu::Used));
    assert_eq!(measured("lint"), Some(Cpu::Idle));
}

#[test]
fn a_command_the_earlier_look_did_not_read_is_not_measured() {
    let cpu = Progress::default().compare(&read(&[("lint", 10, "a", 500)]));
    assert!(cpu.is_empty());
}

#[test]
fn only_a_stall_beside_a_paused_command_of_its_workspace_is_suspected() {
    let commands = [
        command("lint", "api", Run::Running),
        command("doctest", "api", Run::Paused),
        command("test", "web", Run::Paused),
        command("fmt", "api", Run::Running),
    ];
    let suspected = suspected(&commands, &ids(&["lint"]));
    let pairs: Vec<_> = (suspected.iter())
        .map(|sighting| (sighting.waiter.as_str(), sighting.holder.as_str()))
        .collect();
    assert_eq!(pairs, [("lint", "doctest")]);
}

#[test]
fn an_unrelated_command_of_the_workspace_that_progresses_is_not_suspected() {
    let commands = [
        command("lint", "api", Run::Running),
        command("doctest", "api", Run::Paused),
    ];
    assert!(suspected(&commands, &HashSet::new()).is_empty());
}
