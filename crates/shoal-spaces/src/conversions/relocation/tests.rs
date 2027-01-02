use super::*;

fn leaving(untold: Option<Untold>) -> Leaving {
    Leaving {
        agent: "claude".into(),
        session: Some("s1".into()),
        execution: "e1".to_owned().into(),
        origin: None,
        model: Default::default(),
        untold,
        restart: None,
    }
}

fn changed_to_worker(forks: bool) -> Untold {
    Untold {
        brief: HandoffBrief {
            told: "first".into(),
            note: Some("note".into()),
        },
        forks,
        mode: "worker".into(),
    }
}

fn moved(untold: Option<Untold>, mode: &str) -> LastSession {
    let name = "login".parse().unwrap();
    forked(&name, leaving(untold), mode.into(), Default::default())
}

#[test]
fn an_agent_that_moves_is_still_told_what_it_was_not() {
    let told = moved(None, "worker");
    assert_eq!((told.converted, told.handoff), (true, None));
    for forks in [true, false] {
        let untold = changed_to_worker(forks);
        let kept = moved(Some(untold.clone()), "worker");
        assert_eq!((kept.converted, kept.handoff), (forks, Some(untold.brief)));
    }
}

#[test]
fn an_agent_that_moves_into_another_mode_is_told_of_it_after_its_brief() {
    let brief = moved(Some(changed_to_worker(true)), "plan").handoff;
    let brief = brief.expect("the brief it was not told");
    assert!(
        brief.told.starts_with("first\n\n")
            && brief.told.contains("from the worker mode to the plan mode"),
        "{}",
        brief.told
    );
    assert_eq!(brief.note.as_deref(), Some("note"));
}

#[test]
fn an_agent_that_moves_before_its_fresh_start_still_starts_fresh() {
    let restart = Some(RestartBrief {
        fresh: true,
        prompt: Some("Check disk usage".into()),
    });
    let cleared = Leaving {
        session: None,
        restart: restart.clone(),
        ..leaving(None)
    };
    let name = "login".parse().unwrap();
    let moved = forked(&name, cleared, "worker".into(), Default::default());
    assert_eq!((moved.session, moved.converted), (None, false));
    assert_eq!(moved.restart, restart);
}
