use clap::Parser as _;

use super::*;

#[test]
fn stopping_the_daemon_waits_unless_told_to_refuse_or_force() {
    let when = |flags: &[&str]| {
        let line = ["shoal", "daemon", "restart"].iter().chain(flags);
        let cli = crate::cli::Cli::try_parse_from(line)?;
        let Some(crate::cli::Command::Service(ServiceCommand::Daemon {
            command: DaemonCommand::Restart(DaemonRestartArgs { wait }),
        })) = cli.command
        else {
            panic!("expected daemon restart");
        };
        Ok::<_, clap::Error>(wait.when())
    };
    assert_eq!(when(&[]).unwrap(), ExitWhen::Idle);
    assert_eq!(when(&["--no-wait"]).unwrap(), ExitWhen::IfIdle);
    assert_eq!(when(&["--force"]).unwrap(), ExitWhen::Now);
}

#[test]
fn reading_the_slow_record_without_a_machine_names_this_one() {
    use shoal_protocol::hub::MachineSelector;
    let machine = |flags: &[&str]| {
        let line = ["shoal", "daemon", "slow"].iter().chain(flags);
        let cli = crate::cli::Cli::try_parse_from(line).unwrap();
        let Some(crate::cli::Command::Service(ServiceCommand::Daemon {
            command: DaemonCommand::Slow(slow),
        })) = cli.command
        else {
            panic!("expected daemon slow");
        };
        slow.machine
    };
    assert_eq!(machine(&[]), None);
    assert_eq!(machine(&["--machine"]), Some(MachineSelector::This));
    assert_eq!(
        machine(&["--machine", "desk"]),
        Some(MachineSelector::Named("desk".into()))
    );
}
