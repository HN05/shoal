use shoal_protocol::skills::{ContentKind, InstructionsStatus};

use super::*;

fn skill(name: &str, origin: SkillOrigin, tools: &[&str]) -> SkillStatus {
    SkillStatus {
        name: name.into(),
        origin,
        tools: tools.iter().map(|tool| (*tool).to_owned()).collect(),
    }
}

#[test]
fn each_source_and_skill_shows_where_it_stands() {
    let now = UnixTime::now();
    let listing = SkillListing {
        sources: vec![SourceStatus {
            name: "team".into(),
            location: "https://example.com/skills".into(),
            kinds: vec![ContentKind::Skills],
            last_fetch: Some(now),
            error: Some("could not resolve host".into()),
            instructions: None,
        }],
        skills: vec![
            skill(
                "pdf",
                SkillOrigin::Source {
                    source: "team".into(),
                },
                &["claude", "codex"],
            ),
            skill("notes", SkillOrigin::Local, &["claude"]),
            skill(
                "shoal",
                SkillOrigin::Clash {
                    sources: vec!["team".into()],
                    built_in: true,
                },
                &[],
            ),
        ],
    };
    let text = lines(&listing, Palette::stdout(true), now).join("\n");
    for fragment in [
        "team",
        "https://example.com/skills",
        "skills",
        "error: could not resolve host",
        "source team",
        "claude, codex",
        "local",
        "clash: shoal, team",
    ] {
        assert!(text.contains(fragment), "{text}");
    }
}

#[test]
fn an_empty_machine_says_so() {
    let text = lines(
        &SkillListing::default(),
        Palette::stdout(true),
        UnixTime::now(),
    )
    .join("\n");
    assert!(text.contains("None configured"), "{text}");
    assert!(text.contains("None installed"), "{text}");
}

#[test]
fn a_source_with_instructions_shows_the_tools_that_hold_them_and_its_unused_files() {
    let now = UnixTime::now();
    let listing = SkillListing {
        sources: vec![SourceStatus {
            name: "personal".into(),
            location: "https://example.com/rules".into(),
            kinds: vec![ContentKind::Instructions],
            last_fetch: None,
            error: None,
            instructions: Some(InstructionsStatus {
                tools: vec!["claude".into(), "codex".into()],
                unused: vec!["cluade".into()],
            }),
        }],
        skills: Vec::new(),
    };
    let text = lines(&listing, Palette::stdout(false), now).join("\n");
    for fragment in ["Instructions", "in claude, codex", "unused: cluade.md"] {
        assert!(text.contains(fragment), "{text}");
    }
}
