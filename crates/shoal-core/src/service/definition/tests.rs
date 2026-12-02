use super::*;

fn paths() -> Paths {
    Paths::for_test("/tmp/a & b/%name/$data")
}

#[test]
fn launch_agent_preserves_literal_arguments() {
    let definition = definition(&paths(), Path::new("/tmp/a & b/shoal"), Platform::Mac).unwrap();
    let value = plist::Value::from_reader_xml(definition.content.as_bytes()).unwrap();
    assert_eq!(
        value.as_dictionary().unwrap()["ExitTimeOut"].as_unsigned_integer(),
        Some(SERVICE_STOP_TIMEOUT.as_secs())
    );
    let args = value.as_dictionary().unwrap()["ProgramArguments"]
        .as_array()
        .unwrap();
    assert_eq!(args[0].as_string(), Some("/tmp/a & b/shoal"));
    assert_eq!(args[2].as_string(), Some("/tmp/a & b/%name/$data/state"));
}

#[test]
fn systemd_escapes_expansion_and_quotes() {
    assert_eq!(
        systemd_quote("/a %n/$HOME/\"b", true).unwrap(),
        "\"/a %%n/$$HOME/\\\"b\""
    );
    assert!(systemd_quote("/a\nExecStart=bad", true).is_err());
    let definition = definition(&paths(), Path::new("/tmp/shoal"), Platform::Linux).unwrap();
    assert!(
        definition
            .content
            .lines()
            .any(|line| { line == format!("TimeoutStopSec={}", SERVICE_STOP_TIMEOUT.as_secs()) })
    );
    assert!(
        definition
            .content
            .lines()
            .any(|line| line == "OOMPolicy=continue")
    );
    assert!(
        definition.content.contains("%%name/$$data"),
        "{}",
        definition.content
    );
}

#[test]
fn a_definition_starts_what_it_was_rendered_for() {
    let launch = Launch {
        executable: "/tmp/a & b/%n/$shoal \"x\\y".into(),
        search_path: "/opt/%p/$bin:/a \"b\\c\":/usr/bin".into(),
    };
    for platform in [Platform::Mac, Platform::Linux] {
        let rendered = render(&paths(), &launch, platform).unwrap();
        assert_eq!(super::launch(&rendered.content, platform).unwrap(), launch);
    }
}

#[test]
fn the_unit_runs_the_daemon_in_shoals_slice_at_the_daemons_weight() {
    let definition = definition(&paths(), Path::new("/tmp/shoal"), Platform::Linux).unwrap();
    let service: Vec<&str> = (definition.content.lines())
        .skip_while(|line| *line != "[Service]")
        .take_while(|line| !line.is_empty())
        .collect();
    let weight = crate::process::tier::weight(Tier::Daemon);
    for expected in [
        "Slice=shoal.slice".to_owned(),
        format!("CPUWeight={weight}"),
        format!("IOWeight={weight}"),
    ] {
        assert!(
            service.contains(&expected.as_str()),
            "{}",
            definition.content
        );
    }
}
