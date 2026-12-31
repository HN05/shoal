use super::*;

const VIEW: Accepts = Accepts {
    kinds: &Kind::ALL,
    sets: true,
    members: true,
    owned: true,
};

const STATUS: Accepts = Accepts {
    kinds: &Kind::ALL,
    sets: true,
    members: false,
    owned: true,
};

const SPACES: Accepts = Accepts {
    kinds: &[Kind::Space],
    sets: true,
    members: false,
    owned: true,
};

fn selector(text: &str) -> Selector {
    Selector::parse(text).unwrap()
}

fn texts(accepts: Accepts, word: &str) -> Vec<String> {
    let words = accepts.words(&Typing::of(word));
    words.into_iter().map(|word| word.text).collect()
}

#[test]
fn a_word_goes_on_after_its_last_owner_or_filter_separator() {
    assert_eq!(Typing::of(""), Typing::Alone);
    assert_eq!(Typing::of("pr4"), Typing::Alone);
    assert_eq!(Typing::of("s12/"), Typing::After(selector("s12")));
    assert_eq!(Typing::of("r3/pr"), Typing::After(selector("r3")));
    let filter = |kind, head: &str| Typing::Filter {
        kind,
        head: head.to_owned(),
    };
    assert_eq!(Typing::of("m1/s:"), filter(Kind::Space, "m1/s:"));
    assert_eq!(Typing::of("pr:open,-dr"), filter(Kind::Pr, "pr:open,-"));
    assert_eq!(
        Typing::of("m1/s:-done/pr:o"),
        filter(Kind::Pr, "m1/s:-done/pr:")
    );
}

#[test]
fn a_set_goes_on_with_each_step_toward_the_positions_kinds_down_and_up() {
    let step = Typing::Step {
        kinds: vec![Kind::Space],
        head: "m1/s:-done".into(),
    };
    assert_eq!(Typing::of("m1/s:-done/"), step);
    assert_eq!(Typing::of("m1/s:-done//"), step);
    let steps = texts(SPACES, "m1/s/");
    for word in ["m1/s/s", "m1/s//s", "m1/s/..", "m1/s/pr", "m1/s//pr"] {
        assert!(steps.contains(&word.to_owned()), "{word}: {steps:?}");
    }
    assert!(!steps.contains(&"m1/s//m".to_owned()), "{steps:?}");
    assert!(SPACES.numbered(&Typing::of("m1/s/")).is_empty());
}

#[test]
fn an_entity_goes_on_with_middle_steps_down_and_up() {
    let steps = texts(SPACES, "i42/");
    for word in ["i42/s", "i42/i", "i42//i", "i42/.."] {
        assert!(steps.contains(&word.to_owned()), "{word}: {steps:?}");
    }
    let down = texts(SPACES, "i42//");
    for word in ["i42//i", "i42//s"] {
        assert!(down.contains(&word.to_owned()), "{word}: {down:?}");
    }
    let up = texts(SPACES, "s6/");
    assert!(up.contains(&"s6/..".to_owned()), "{up:?}");
}

#[test]
fn an_unknown_owner_completes_nothing() {
    for word in ["x9:", "x9/", "./", "r12:open/pr4"] {
        assert_eq!(Typing::of(word), Typing::Nothing, "{word}");
    }
}

#[test]
fn a_position_taking_sets_offers_each_kind_a_step_leads_to_alone() {
    let alone = texts(STATUS, "");
    assert!(alone.contains(&"pr".to_owned()), "{alone:?}");
    assert!(!alone.contains(&"post".to_owned()), "{alone:?}");
    let one = Accepts {
        sets: false,
        ..STATUS
    };
    assert!(texts(one, "").is_empty());
}

#[test]
fn an_owner_goes_on_with_the_steps_to_kinds_the_position_takes() {
    let steps = texts(SPACES, "m1/");
    for word in ["m1/s", "m1//s"] {
        assert!(steps.contains(&word.to_owned()), "{word}: {steps:?}");
    }
    let steps = texts(STATUS, "i42/");
    assert!(steps.contains(&"i42/s".to_owned()), "{steps:?}");
    assert!(!steps.contains(&"i42/ci".to_owned()), "{steps:?}");
}

#[test]
fn only_a_position_that_takes_members_offers_properties_and_sections() {
    let viewed = texts(VIEW, "pr42/");
    for word in ["pr42/title", "pr42/diff", "pr42/commits", "pr42/ci"] {
        assert!(viewed.contains(&word.to_owned()), "{word}: {viewed:?}");
    }
    let steps = texts(STATUS, "pr42/");
    for word in ["pr42/title", "pr42/diff"] {
        assert!(!steps.contains(&word.to_owned()), "{word}: {steps:?}");
    }
}

#[test]
fn a_slash_after_a_set_offers_its_properties_sections_and_steps() {
    let words = texts(VIEW, "m:online/");
    for word in [
        "m:online/name",
        "m:online/memory/free",
        "m:online/usage",
        "m:online/s",
    ] {
        assert!(words.contains(&word.to_owned()), "{word}: {words:?}");
    }
    assert_eq!(texts(VIEW, "m1/memory/f"), ["m1/memory/free"]);
}

#[test]
fn a_step_without_records_is_not_offered() {
    let words = texts(VIEW, "ci7/");
    assert!(words.contains(&"ci7/pr".to_owned()), "{words:?}");
    assert!(!words.contains(&"ci7/a".to_owned()), "{words:?}");
}

#[test]
fn siblings_offer_only_what_each_of_them_holds() {
    let words = texts(VIEW, "s3/pr,i/");
    for word in ["s3/pr,i/title", "s3/pr,i/s"] {
        assert!(words.contains(&word.to_owned()), "{word}: {words:?}");
    }
    assert!(!words.contains(&"s3/pr,i/checks".to_owned()), "{words:?}");
    assert!(!words.contains(&"s3/pr,i/ci".to_owned()), "{words:?}");
}

#[test]
fn a_comma_offers_the_siblings_not_yet_named_of_the_same_sort() {
    let words = texts(VIEW, "s:blocked/name,state,");
    assert_eq!(
        words[..4],
        [
            "s:blocked/name,state,mode",
            "s:blocked/name,state,worktree",
            "s:blocked/name,state,priority",
            "s:blocked/name,state,progress",
        ]
    );
    assert!(
        !words.contains(&"s:blocked/name,state,s".to_owned()),
        "{words:?}"
    );
    let down = texts(VIEW, "i42//i,");
    assert_eq!(down, ["i42//i,s"]);
    assert!(texts(VIEW, "s3/..,").is_empty());
    let words = texts(VIEW, "m1/name,mem");
    assert!(words.contains(&"m1/name,memory".to_owned()), "{words:?}");
    let steps = texts(VIEW, "s3/pr,");
    assert!(steps.contains(&"s3/pr,i".to_owned()), "{steps:?}");
    assert!(!steps.contains(&"s3/pr,pr".to_owned()), "{steps:?}");
    assert!(!steps.contains(&"s3/pr,name".to_owned()), "{steps:?}");
    let beside = texts(VIEW, "s3/progress,");
    for word in ["s3/progress,leases", "s3/progress,name"] {
        assert!(beside.contains(&word.to_owned()), "{word}: {beside:?}");
    }
    assert!(
        !beside.contains(&"s3/progress,progress".to_owned()),
        "{beside:?}"
    );
    assert_eq!(texts(VIEW, "m1/memory/free,"), Vec::<String>::new());
    for typed in ["s3/pr,", "s3//s,", "m1/name,"] {
        assert!(texts(STATUS, typed).is_empty(), "{typed}");
    }
}

#[test]
fn every_offered_word_parses() {
    for typed in [
        "s3/",
        "m:online/",
        "s3/pr,",
        "s3//s,",
        "i42//i,",
        "s3/..,",
        "m1/name,",
        "m./",
        "m./memory/",
        "m./name,",
        "s3/progress,",
        "s3/pr,i/",
        "m[",
        "m1/s:",
        "r12/pr[draft & ",
        "s./",
        "m[memory/free<10",
        "s[worktree=",
    ] {
        for text in texts(VIEW, typed) {
            let whole = match conditions::unclosed(&text) {
                Some(_) => format!("{text}]"),
                None => text.clone(),
            };
            match Path::parse_all(&whole) {
                Ok(_) => {}
                // A property that a condition compares awaits its operator.
                Err(crate::Refusal::Predicate { problem, .. })
                    if problem.contains("needs a comparison") => {}
                Err(refusal) => panic!("{typed} offers {text}: {refusal}"),
            }
        }
    }
}

#[test]
fn a_condition_offers_states_and_properties_then_the_units_of_a_size() {
    let words = texts(VIEW, "m1/s[!");
    for word in ["m1/s[!done", "m1/s[!priority"] {
        assert!(words.contains(&word.to_owned()), "{word}: {words:?}");
    }
    let words = texts(VIEW, "m[paused | mem");
    assert!(
        words.contains(&"m[paused | memory/free".to_owned()),
        "{words:?}"
    );
    let words = texts(VIEW, "s3[");
    assert!(words.contains(&"s3[done".to_owned()), "{words:?}");
    let units = texts(VIEW, "m[memory/free<10");
    assert!(
        units.contains(&"m[memory/free<10GiB".to_owned()),
        "{units:?}"
    );
    assert_eq!(
        texts(VIEW, "s[worktree="),
        ["s[worktree=true", "s[worktree=false"]
    );
    for typed in [
        "s[name=\"do",
        "s[priority>8",
        "s:done[",
        "s3:done[",
        "s[done ",
    ] {
        assert!(texts(VIEW, typed).is_empty(), "{typed}");
    }
}

#[test]
fn a_named_entry_completes_only_in_a_section_its_owner_holds() {
    let entry = |section| Typing::Entry {
        owner: selector("s12"),
        section,
    };
    assert_eq!(Typing::of("s12/files/"), entry(Section::Files));
    assert_eq!(Typing::of("s12/files/a[1/b"), entry(Section::Files));
    assert_eq!(Typing::of("s12/progress/"), Typing::Nothing);
    assert_eq!(Typing::of("m1/files/"), Typing::Nothing);
    assert_eq!(Typing::of("s/files/"), Typing::Nothing);
}

#[test]
fn a_lease_completes_after_its_kind_and_its_pool() {
    let entry = |section| Typing::Entry {
        owner: selector("s12"),
        section,
    };
    assert_eq!(Typing::of("s12/ports/"), entry(Section::Ports));
    assert_eq!(Typing::of("s12/secrets/to"), entry(Section::Secrets));
    assert_eq!(Typing::of("s12/resources/"), entry(Section::Resources));
    assert_eq!(
        Typing::of("s12/resources/devices/te"),
        entry(Section::Resources)
    );
    assert_eq!(Typing::of("i42/ports/"), Typing::Nothing);
}

#[test]
fn a_filter_offers_the_states_of_its_sets_kind() {
    let negated = texts(SPACES, "m1/s:-do");
    assert_eq!(negated.len(), Kind::Space.filters().len());
    assert!(negated.contains(&"m1/s:-done".to_owned()), "{negated:?}");
    assert_eq!(texts(STATUS, "a:"), ["a:unread", "a:read"]);
    assert_eq!(texts(STATUS, "a8:"), ["a8:unread", "a8:read"]);
}

#[test]
fn an_owner_numbers_only_the_kinds_it_owns() {
    let numbered = |accepts: Accepts, word| accepts.numbered(&Typing::of(word));
    assert_eq!(numbered(VIEW, "r12/"), [Kind::Issue, Kind::Pr, Kind::Ci]);
    assert_eq!(numbered(VIEW, "s3/"), [Kind::Thread, Kind::Approval]);
    assert_eq!(numbered(SPACES, "s"), [Kind::Space]);
    assert!(numbered(SPACES, "m1/").is_empty());
    assert!(numbered(STATUS, "m1/s:").is_empty());
    let bare = Accepts {
        owned: false,
        ..VIEW
    };
    assert!(numbered(bare, "r12/").is_empty());
    assert_eq!(numbered(bare, "pr"), Kind::ALL);
}
