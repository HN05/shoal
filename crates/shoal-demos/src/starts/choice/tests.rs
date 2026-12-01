use super::*;
use shoal_protocol::demos::Preset;

fn demo(cmd: &[&str]) -> Demo {
    Demo {
        cmd: cmd.iter().map(|arg| (*arg).to_owned()).collect(),
        preset: None,
        open: None,
        scheme: None,
        viewer: None,
        ports: None,
    }
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn a_command_names_an_ad_hoc_demo_and_otherwise_the_configuration_decides() {
    let one = BTreeMap::from([("tui".to_owned(), demo(&["cargo", "run"]))]);
    let chosen = choose(&one, None, Vec::new()).unwrap();
    assert_eq!(chosen.name, "tui");
    assert_eq!(chosen.command, words(&["cargo", "run"]));

    let ad_hoc = choose(&one, None, words(&["./prototype"])).unwrap();
    assert_eq!(ad_hoc.name, DEFAULT_NAME);
    assert_eq!(ad_hoc.command, words(&["./prototype"]));
    // A command under a configured name keeps the rest of its definition.
    let mut web = demo(&["npm", "run", "dev"]);
    web.preset = Some(Preset::Web);
    let two = BTreeMap::from([
        ("tui".to_owned(), demo(&["cargo", "run"])),
        ("web".to_owned(), web),
    ]);
    let replaced = choose(&two, Some("web".into()), words(&["vite"])).unwrap();
    assert_eq!(replaced.command, words(&["vite"]));
    assert_eq!(replaced.demo.preset, Some(Preset::Web));

    let error = choose(&two, None, Vec::new()).unwrap_err().to_string();
    assert!(error.contains("tui, web"), "{error}");
    let error = choose(&two, Some("api".into()), Vec::new())
        .unwrap_err()
        .to_string();
    assert!(error.contains("tui, web"), "{error}");
    assert!(choose(&BTreeMap::new(), None, Vec::new()).is_err());
    assert!(choose(&BTreeMap::new(), Some("ls".into()), words(&["x"])).is_err());
}

#[test]
fn start_options_replace_the_configured_parts() {
    let chosen = choose(
        &BTreeMap::from([("web".to_owned(), demo(&["serve"]))]),
        None,
        Vec::new(),
    )
    .unwrap()
    .with(Overrides {
        preset: Some(Preset::Web),
        scheme: None,
        open: Some("echo $PORT".into()),
        ports: vec!["api".into()],
    });
    assert_eq!(chosen.demo.preset, Some(Preset::Web));
    assert_eq!(
        chosen.demo.open.as_deref(),
        Some(&["sh".to_owned(), "-c".into(), "echo $PORT".into()][..])
    );
    assert_eq!(chosen.demo.ports.as_deref(), Some(&["api".to_owned()][..]));
}

#[test]
fn start_options_are_checked_before_anything_is_chosen() {
    let start = Start {
        name: None,
        command: Vec::new(),
        overrides: Overrides {
            open: Some(" ".into()),
            ..Overrides::default()
        },
        queue: false,
        launch: "launch".into(),
        env: None,
    };
    let error = chosen(&BTreeMap::new(), &start).unwrap_err().to_string();
    assert!(error.contains("--open"), "{error}");
}

#[test]
fn web_demos_reserve_a_port_named_after_them_unless_ports_are_configured() {
    let chosen = |preset, ports: Option<Vec<String>>| Chosen {
        name: "site".into(),
        demo: Demo {
            cmd: vec!["serve".into()],
            preset,
            open: None,
            scheme: None,
            viewer: None,
            ports,
        },
        command: Vec::new(),
    };
    assert_eq!(chosen(Some(Preset::Web), None).port_names(), ["site"]);
    assert_eq!(
        chosen(Some(Preset::Web), Some(vec!["web".into()])).port_names(),
        ["web"]
    );
    assert_eq!(chosen(Some(Preset::Server), None).port_names(), ["site"]);
    assert!(chosen(None, None).port_names().is_empty());
}
