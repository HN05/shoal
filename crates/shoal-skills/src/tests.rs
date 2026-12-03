use std::{fs, path::Path, time::Duration};

use shoal_core::skills::BUILT_IN;

use super::*;

const SCHEMAS: shoal_store::Schemas = &[&shoal_daemon_base::SCHEMA];

struct Fixture {
    home: tempfile::TempDir,
    _state: tempfile::TempDir,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    skills: Arc<Skills>,
}

/// The service under global config `text`, for a home where Claude Code's
/// and Codex's config homes exist.
async fn fixture(text: &str) -> Fixture {
    let home = tempfile::tempdir().unwrap();
    for config_home in [".claude", ".codex"] {
        fs::create_dir(home.path().join(config_home)).unwrap();
    }
    let state = tempfile::tempdir().unwrap();
    let store =
        shoal_store::test_support::unsynced_store_with(state.path().join("state.db"), SCHEMAS)
            .await
            .unwrap();
    let notifications = Arc::new(Notifications::new(store));
    let config = Arc::new(ConfigState::new(
        shoal_core::test_support::global_config(text),
        Default::default(),
    ));
    let skills = Arc::new(Skills::new(
        config.clone(),
        notifications.clone(),
        home.path().to_owned(),
        // Never the developer's own: the test's home holds every location.
        BTreeMap::new(),
    ));
    Fixture {
        home,
        _state: state,
        config,
        notifications,
        skills,
    }
}

impl Fixture {
    fn holds_shoal_skill(&self, relative: &str) -> bool {
        let file = self.home.path().join(relative).join("shoal/SKILL.md");
        fs::read_to_string(file).ok().as_deref() == Some(BUILT_IN[0].contents)
    }

    /// Wait until the skill directory at `relative` holds Shoal's skill.
    async fn installed(&self, relative: &str) {
        let wait = async {
            while !self.holds_shoal_skill(relative) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        // A hang guard: the pass runs at once.
        tokio::time::timeout(Duration::from_secs(60), wait)
            .await
            .unwrap_or_else(|_| panic!("no skill installed in {relative}"));
    }

    async fn alerts(&self) -> Vec<String> {
        let alerts = self.notifications.list(false, u32::MAX).await.unwrap();
        alerts.into_iter().map(|alert| alert.message).collect()
    }
}

#[tokio::test]
async fn every_tool_in_use_receives_the_skill_and_hears_of_a_local_one_once() {
    let fixture = fixture("").await;
    let grok = fixture.home.path().join(".grok/skills/shoal");
    fs::create_dir_all(&grok).unwrap();
    fs::write(grok.join("SKILL.md"), "the user's").unwrap();
    fixture.skills.install_everywhere().await;
    assert!(fixture.holds_shoal_skill(".claude/skills"));
    assert!(fixture.holds_shoal_skill(".agents/skills"));
    fixture.skills.install_everywhere().await;
    let alerts = fixture.alerts().await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains(".grok/skills"), "{alerts:?}");
    assert_eq!(
        fs::read_to_string(grok.join("SKILL.md")).unwrap(),
        "the user's"
    );
}

#[tokio::test]
async fn a_launch_installs_only_its_own_tools_skill() {
    let fixture = fixture("").await;
    let settings = fixture
        .config
        .current()
        .resolve(&Default::default())
        .unwrap();
    let agent = Agent::unchecked("codex".into());
    (fixture.skills)
        .install_for(&agent, &settings, &BTreeMap::new())
        .await;
    assert!(fixture.holds_shoal_skill(".agents/skills"));
    assert!(!fixture.home.path().join(".claude/skills").exists());
}

#[tokio::test]
async fn a_tool_turned_off_receives_nothing() {
    let fixture = fixture("[agents.claude]\nenabled = false\n").await;
    fixture.skills.install_everywhere().await;
    assert!(!fixture.home.path().join(".claude/skills").exists());
    assert!(fixture.holds_shoal_skill(".agents/skills"));
}

#[tokio::test]
async fn skills_are_installed_at_startup_and_after_a_reload() {
    let fixture = fixture("").await;
    let running = tokio::spawn(run(fixture.skills.clone()));
    fixture.installed(".claude/skills").await;
    let configured = "[machine.agents.notes]\nskill_dir = '~/notes'\n";
    fixture
        .config
        .publish(shoal_core::test_support::global_config(configured));
    fixture.installed("notes").await;
    running.abort();
    assert!(Path::new(&fixture.home.path().join("notes/.shoal-skills.json")).is_file());
}

#[tokio::test]
async fn a_launch_takes_its_spaces_config_location_over_the_daemons() {
    let fixture = fixture("").await;
    let space = fixture.home.path().join("space-claude");
    fs::create_dir(&space).unwrap();
    let settings = fixture
        .config
        .current()
        .resolve(&Default::default())
        .unwrap();
    let environment = BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), space.clone().into())]);
    let agent = Agent::unchecked("claude".into());
    (fixture.skills)
        .install_for(&agent, &settings, &environment)
        .await;
    assert!(fixture.holds_shoal_skill("space-claude/skills"));
    assert!(!fixture.home.path().join(".claude/skills").exists());
}
