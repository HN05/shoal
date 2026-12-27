use super::*;

#[test]
fn load_sets_the_thresholds_the_file_leaves_out() {
    let mut balanced = Overload::default();
    balanced.follow_load(Load::Balanced, &toml::Table::new());
    assert_eq!(balanced, Overload::default());
    for load in [Load::Light, Load::Balanced, Load::Full] {
        let mut settings = Overload::default();
        settings.follow_load(load, &toml::Table::new());
        settings.validate().unwrap();
        assert!(settings.warning.memory_used_percent < settings.memory.used_percent);
        assert!(settings.warning.memory_stall_percent < settings.memory.stall_percent);
    }
    let text =
        "[warning]\ncpu_used_percent = 70\nmemory_stall_percent = 15\n[memory]\nused_percent = 96";
    let mut settings: Overload = toml::from_str(text).unwrap();
    settings.follow_load(Load::Full, &toml::from_str(text).unwrap());
    assert_eq!(settings.warning.cpu_used_percent, 70);
    assert_eq!(settings.warning.memory_stall_percent, 15);
    assert_eq!(settings.memory.used_percent, 96);
    assert_eq!(
        settings.recovery.memory_used_percent,
        Load::Full.memory().recovery
    );
    assert_eq!(
        settings.memory.stall_percent,
        Load::Full.memory_stall().stop
    );
    assert_eq!(
        settings.recovery.memory_stall_percent,
        Load::Full.memory_stall().recovery
    );
}

#[test]
fn settings_are_bounded() {
    let defaults = Overload::default();
    defaults.validate().unwrap();
    for text in [
        "cooldown_seconds = 0",
        "[recovery]\nmemory_used_percent = 95",
        "[recovery]\nsustained_seconds = 0",
        "[memory]\nused_percent = 0",
        "[memory]\nused_percent = 100",
        "[memory]\nsustained_seconds = 86401",
        "[memory]\nstall_percent = 0",
        "[memory]\nstall_percent = 100",
        "[recovery]\nmemory_stall_percent = 0",
        "[memory]\nstall_percent = 30\n[recovery]\nmemory_stall_percent = 30",
        "[warning]\nmemory_stall_percent = 0",
        "[memory]\nstall_percent = 30\n[warning]\nmemory_stall_percent = 31",
        "[disk]\nstop_free_gib = 0",
        "[disk]\ncleanup_free_gib = 1",
        "[disk]\ncleanup_free_gib = 1048577",
        "[disk]\nreset_free_gib = 4",
        "[disk]\nreset_free_gib = 1048577",
        "[warning]\nmemory_used_percent = 100",
        "[warning]\ncpu_used_percent = 0",
        "[warning]\ncpu_sustained_seconds = 0",
        "[warning]\ndisk_free_gib = 0",
        "[warning]\nrepeat_minutes = 0",
        "[memory]\noverrun_gib = 1048577",
        "[memory]\noverrun_minutes = 1441",
    ] {
        let config: Overload = toml::from_str(text).unwrap();
        assert!(config.validate().is_err(), "{text}");
    }
    // Lowering a stop threshold below the default warning stays valid.
    let config: Overload =
        toml::from_str("[memory]\nused_percent = 85\n[recovery]\nmemory_used_percent = 80")
            .unwrap();
    config.validate().unwrap();
    // A stall warning may equal the stop, which waits for its window.
    let config: Overload =
        toml::from_str("[memory]\nstall_percent = 30\n[warning]\nmemory_stall_percent = 30")
            .unwrap();
    config.validate().unwrap();
    let config: Overload = toml::from_str("[memory]\nenabled = false").unwrap();
    assert!(!config.memory.enabled);
    assert_eq!(config.memory.used_percent, defaults.memory.used_percent);
    assert!(toml::from_str::<Overload>("[memory]\nunknown = true").is_err());
    assert!(crate::config::repo::parse("[overload.memory]\nenabled = false").is_err());
}

#[test]
fn disk_levels_may_coincide_at_the_upper_bound() {
    let mut settings = Overload::default();
    settings.disk.stop_free_gib = MAX_FREE_GIB;
    settings.disk.cleanup_free_gib = MAX_FREE_GIB;
    settings.disk.reset_free_gib = MAX_FREE_GIB;
    settings.validate().unwrap();
    assert_eq!(settings.disk.reset_free_bytes(), 1 << 50);
}

#[test]
fn load_sets_the_overrun_margin_from_free_swap() {
    let memory = Memory::default();
    let swap = 8 << 30;
    let light = memory.overrun_margin(Load::Light, swap);
    let balanced = memory.overrun_margin(Load::Balanced, swap);
    let full = memory.overrun_margin(Load::Full, swap);

    assert_eq!(light.bytes, 0);
    assert_eq!(balanced.bytes, 4 << 30);
    assert_eq!(full.bytes, swap);
    assert!(balanced.lasts < full.lasts, "{balanced:?} {full:?}");
    assert_eq!(memory.overrun_margin(Load::Full, 0).bytes, 0);
    assert_eq!(
        [light, balanced, full].map(|margin| margin.extends_while_it_helps),
        [false, false, true]
    );
}

#[test]
fn overrun_settings_override_the_margin_load_sets() {
    let memory: Memory = toml::from_str("overrun_gib = 2\noverrun_minutes = 1").unwrap();

    let margin = memory.overrun_margin(Load::Light, 8 << 30);

    assert_eq!(
        margin,
        OverrunMargin {
            bytes: 2 << 30,
            lasts: Duration::from_secs(60),
            extends_while_it_helps: false,
        }
    );
}
