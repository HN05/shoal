use std::{fs, path::Path, time::Duration};

use shoal_core::skills::BUILT_IN;
use shoal_protocol::skills::{ContentKind, SkillOrigin};

use super::*;

const SCHEMAS: shoal_store::Schemas = &[&shoal_daemon_base::SCHEMA];

pub(crate) struct Fixture {
    pub(crate) home: tempfile::TempDir,
    pub(crate) state: tempfile::TempDir,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    pub(crate) skills: Arc<Skills>,
}

/// The service under global config `text`, for a home where Claude Code's
/// and Codex's config homes exist.
pub(crate) async fn fixture(text: &str) -> Fixture {
    fixture_in(tempfile::tempdir().unwrap(), text).await
}

/// [`fixture`] for `home`, where a test made what the config names.
pub(crate) async fn fixture_in(home: tempfile::TempDir, text: &str) -> Fixture {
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
        state.path().join("sources"),
        state.path().join("skill-edits"),
    ));
    Fixture {
        home,
        state,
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

    pub(crate) async fn alerts(&self) -> Vec<String> {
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
    let configured = "[agents.notes]\nskill_dir = '~/notes'\n";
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

pub(crate) fn write_skill(folder: &Path, contents: &str) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("SKILL.md"), contents).unwrap();
}

pub(crate) fn directory_source(name: &str, path: &Path) -> String {
    format!(
        "[machine.sources.{name}]\npath = '{}'\n[machine.sources.{name}.skills]\n",
        path.display()
    )
}

#[tokio::test]
async fn a_sources_skill_reaches_every_tool_and_leaves_with_the_source() {
    let source = tempfile::tempdir().unwrap();
    write_skill(&source.path().join("pdf"), "pdf");
    let fixture = fixture(&directory_source("mine", source.path())).await;
    fixture.skills.install_everywhere().await;
    for directory in [".claude/skills", ".agents/skills"] {
        let file = fixture.home.path().join(directory).join("pdf/SKILL.md");
        assert_eq!(fs::read_to_string(file).unwrap(), "pdf");
    }
    let listing = fixture.skills.list().await.unwrap();
    let pdf = listing
        .skills
        .iter()
        .find(|skill| skill.name == "pdf")
        .unwrap();
    assert_eq!(
        pdf.origin,
        SkillOrigin::Source {
            source: "mine".into()
        }
    );
    for tool in ["claude", "codex"] {
        assert!(pdf.tools.iter().any(|held| held == tool), "{pdf:?}");
    }
    assert_eq!(listing.sources[0].kinds, [ContentKind::Skills]);

    fixture
        .config
        .publish(shoal_core::test_support::global_config(""));
    fixture.skills.install_everywhere().await;
    assert!(!fixture.home.path().join(".claude/skills/pdf").exists());
    assert!(fixture.holds_shoal_skill(".claude/skills"));
}

#[tokio::test]
async fn two_sources_with_one_skill_install_neither_and_alert_once() {
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write_skill(&first.path().join("pdf"), "first");
    write_skill(&second.path().join("pdf"), "second");
    let text = directory_source("first", first.path()) + &directory_source("second", second.path());
    let fixture = fixture(&text).await;
    fixture.skills.install_everywhere().await;
    fixture.skills.install_everywhere().await;
    assert!(!fixture.home.path().join(".claude/skills/pdf").exists());
    let alerts = fixture.alerts().await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("first, second"), "{alerts:?}");
}

#[tokio::test]
async fn an_unreadable_source_keeps_what_it_installed() {
    let source = tempfile::tempdir().unwrap();
    write_skill(&source.path().join("pdf"), "pdf");
    let fixture = fixture(&directory_source("mine", source.path())).await;
    fixture.skills.install_everywhere().await;
    let gone = source.path().to_owned();
    drop(source);
    assert!(!gone.exists());
    fixture.skills.install_everywhere().await;
    fixture.skills.install_everywhere().await;
    assert!(
        fixture
            .home
            .path()
            .join(".claude/skills/pdf/SKILL.md")
            .is_file()
    );
    let alerts = fixture.alerts().await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("could not read"), "{alerts:?}");
    let listing = fixture.skills.list().await.unwrap();
    assert!(listing.sources[0].error.is_some(), "{listing:?}");
}

#[tokio::test]
async fn a_git_sources_skill_is_installed_once_fetched() {
    let root = tempfile::tempdir().unwrap();
    let remote = shoal_core::test_support::repository(root.path(), "skills");
    write_skill(&remote.join("pdf"), "pdf");
    shoal_core::test_support::git(&remote, &["add", "pdf"]);
    shoal_core::test_support::git(&remote, &["commit", "-q", "-m", "pdf"]);
    let text = format!(
        "[machine.sources.team]\nurl = '{}'\n[machine.sources.team.skills]\n",
        remote.display()
    );
    let fixture = fixture(&text).await;
    let running = tokio::spawn(run(fixture.skills.clone()));
    let file = fixture.home.path().join(".claude/skills/pdf/SKILL.md");
    // A hang guard: the first fetch and pass run at once.
    tokio::time::timeout(Duration::from_secs(60), async {
        while !file.is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the source's skill was never installed");
    running.abort();
    let listing = fixture.skills.list().await.unwrap();
    assert!(listing.sources[0].last_fetch.is_some(), "{listing:?}");
}

#[tokio::test]
async fn a_request_and_the_background_fetch_clone_a_new_source_in_turn() {
    let root = tempfile::tempdir().unwrap();
    let remote = shoal_core::test_support::repository(root.path(), "skills");
    let text = format!(
        "[machine.sources.team]\nurl = '{}'\n[machine.sources.team.skills]\n",
        remote.display()
    );
    let fixture = fixture(&text).await;
    let source = fixture.skills.enabled_sources().unwrap().remove(0);
    let (_, requested) = tokio::join!(
        fixture.skills.fetch_sources(true),
        fixture.skills.refresh(&source),
    );
    requested.unwrap();
    let alerts = fixture.alerts().await;
    assert!(alerts.is_empty(), "{alerts:?}");
}

#[tokio::test]
async fn a_git_source_that_becomes_a_directory_is_no_longer_due() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing");
    let git = format!(
        "[machine.sources.team]\nurl = '{}'\n[machine.sources.team.skills]\n",
        missing.display()
    );
    let fixture = fixture(&git).await;
    fixture.skills.fetch_sources(true).await;
    assert!(fixture.skills.next_fetch().is_some());
    fixture
        .config
        .publish(shoal_core::test_support::global_config(&directory_source(
            "team",
            root.path(),
        )));
    fixture.skills.fetch_sources(false).await;
    assert_eq!(fixture.skills.next_fetch(), None);
}
