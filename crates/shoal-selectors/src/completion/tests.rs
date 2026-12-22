use super::*;

const VIEW: Accepts = Accepts {
    kinds: &Kind::ALL,
    sets: false,
    sections: true,
    owned: true,
};

const STATUS: Accepts = Accepts {
    kinds: &Kind::ALL,
    sets: true,
    sections: false,
    owned: true,
};

const SPACES: Accepts = Accepts {
    kinds: &[Kind::Space],
    sets: true,
    sections: false,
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
        kind: Kind::Space,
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
fn a_filtered_entity_and_an_unknown_owner_complete_nothing() {
    for word in ["s12:", "x9/", "./"] {
        assert_eq!(Typing::of(word), Typing::Nothing, "{word}");
    }
}

#[test]
fn a_position_taking_sets_offers_each_kind_a_step_leads_to_alone() {
    let alone = texts(STATUS, "");
    assert!(alone.contains(&"pr".to_owned()), "{alone:?}");
    assert!(!alone.contains(&"post".to_owned()), "{alone:?}");
    assert!(texts(VIEW, "").is_empty());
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
fn a_view_offers_its_owners_sections_and_no_steps() {
    assert_eq!(texts(VIEW, "pr42/"), ["pr42/diff", "pr42/commits"]);
    assert!(
        texts(STATUS, "pr42/")
            .iter()
            .all(|text| text != "pr42/diff")
    );
}

#[test]
fn a_filter_offers_the_states_of_its_sets_kind() {
    let negated = texts(SPACES, "m1/s:-do");
    assert_eq!(negated.len(), Kind::Space.filters().len());
    assert!(negated.contains(&"m1/s:-done".to_owned()), "{negated:?}");
    assert_eq!(texts(STATUS, "a:"), ["a:unread", "a:read"]);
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
