use serde_json::json;
use shoal_acp::{Choice, Value as Given};

use super::*;

fn field(key: &str, required: bool, input: Input) -> Field {
    Field {
        key: key.into(),
        title: None,
        description: None,
        required,
        input,
    }
}

fn choices() -> Vec<Choice> {
    ["eu", "us"]
        .map(|value| Choice {
            value: value.into(),
            title: value.to_uppercase(),
        })
        .into()
}

fn form(fields: Vec<Field>) -> Form {
    Form {
        title: None,
        description: None,
        fields,
    }
}

fn region() -> Form {
    let input = Input::Choice {
        options: choices(),
        default: Some("us".into()),
    };
    form(vec![field("region", true, input)])
}

fn deploy() -> Form {
    form(vec![
        field(
            "count",
            true,
            Input::Integer {
                minimum: Some(1),
                maximum: Some(5),
                default: None,
            },
        ),
        field("notify", false, Input::Boolean { default: None }),
        field(
            "why",
            false,
            Input::Text {
                min_length: None,
                max_length: Some(20),
                pattern: Some("^[a-z]*$".into()),
                email: false,
                default: None,
            },
        ),
    ])
}

fn answer(post: i64, action: &str, values: serde_json::Value) -> Answer {
    Answer {
        post: Some(post),
        action: action.into(),
        values: values.as_object().cloned().unwrap_or_default(),
    }
}

#[test]
fn a_single_choice_is_asked_with_a_button_per_option() {
    let (name, post) = question("Which region?\nPick one.", &region());
    assert_eq!(name, "Which region?");
    assert_eq!(post.text, "Which region?\nPick one.");
    let surface = post.ui.expect("the question offers a surface");
    let actions: Vec<(String, String, bool)> = (surface.actions().into_iter())
        .map(|action| (action.id, action.label, action.recommended))
        .collect();
    assert_eq!(
        actions,
        [
            ("1".into(), "EU".into(), false),
            ("2".into(), "US".into(), true)
        ]
    );
}

#[test]
fn a_form_is_asked_as_a_checked_surface_with_its_inputs() {
    let (_, post) = question("Deploy?", &deploy());
    let surface = post.ui.expect("the question offers a surface");
    let checked = surface.clone().checked(&[]);
    assert!(checked.is_ok(), "{checked:?}");
    let submit = surface.action(SUBMIT).expect("a submit action");
    let keys: Vec<&str> = submit
        .inputs
        .iter()
        .map(|input| input.key.as_str())
        .collect();
    assert_eq!(keys, ["count", "notify", "why"]);
    assert!(surface.action(DECLINE).is_some());
    let missing = surface.resolve(SUBMIT, serde_json::Map::new());
    assert!(
        missing.is_err(),
        "a required field must be filled: {missing:?}"
    );
    let given = json!({"count": "3", "notify": true}).as_object().cloned();
    let context = surface.resolve(SUBMIT, given.unwrap_or_default());
    assert_eq!(
        context.ok().map(serde_json::Value::Object),
        Some(json!({"count": 3, "notify": true, "why": ""}))
    );
}

#[test]
fn the_answer_to_the_question_gives_the_values_entered() {
    let answers = [
        answer(1, SUBMIT, json!({"count": 9})),
        answer(4, SUBMIT, json!({"count": 3, "notify": true, "why": ""})),
    ];
    let reply = answer_to(&deploy(), answers.iter(), false, 4);
    let expected = [
        ("count".to_owned(), Given::Integer(3)),
        ("notify".to_owned(), Given::Boolean(true)),
    ];
    assert_eq!(reply, Some(ElicitationAnswer::Accept(expected.into())));
}

#[test]
fn a_chosen_button_gives_its_options_value() {
    let answers = [answer(4, "1", json!({}))];
    let reply = answer_to(&region(), answers.iter(), false, 4);
    let expected = [("region".to_owned(), Given::Text("eu".into()))];
    assert_eq!(reply, Some(ElicitationAnswer::Accept(expected.into())));
}

#[test]
fn declining_or_resolving_without_an_answer_declines() {
    let declined = [answer(4, DECLINE, json!({}))];
    let reply = answer_to(&deploy(), declined.iter(), false, 4);
    assert_eq!(reply, Some(ElicitationAnswer::Decline));
    let earlier = [answer(1, SUBMIT, json!({"count": 9}))];
    assert_eq!(answer_to(&deploy(), earlier.iter(), false, 4), None);
    let reply = answer_to(&deploy(), earlier.iter(), true, 4);
    assert_eq!(reply, Some(ElicitationAnswer::Decline));
}

#[test]
fn the_form_refuses_a_value_out_of_its_bounds() {
    let (_, post) = question("Deploy?", &deploy());
    let surface = post.ui.expect("the question offers a surface");
    let given = |values: serde_json::Value| values.as_object().cloned().unwrap_or_default();
    let over = surface.resolve(SUBMIT, given(json!({"count": "9"})));
    assert!(over.is_err(), "a count above 5 must be refused: {over:?}");
    let within = surface.resolve(SUBMIT, given(json!({"count": "5"})));
    assert!(within.is_ok(), "{within:?}");
    let long = surface.resolve(SUBMIT, given(json!({"count": "2", "why": "x".repeat(21)})));
    assert!(
        long.is_err(),
        "a reason over 20 characters must be refused: {long:?}"
    );
}

#[test]
fn an_answer_the_schema_refuses_declines() {
    for values in [
        json!({"count": 9}),
        json!({"count": 2.5}),
        json!({"notify": true}),
        json!({"count": 2, "why": "x".repeat(21)}),
    ] {
        let answers = [answer(4, SUBMIT, values.clone())];
        let reply = answer_to(&deploy(), answers.iter(), false, 4);
        assert_eq!(reply, Some(ElicitationAnswer::Decline), "{values}");
    }
}

#[test]
fn an_integer_answer_keeps_every_digit() {
    let wide = form(vec![field(
        "id",
        true,
        Input::Integer {
            minimum: None,
            maximum: None,
            default: None,
        },
    )]);
    let answers = [answer(4, SUBMIT, json!({"id": 9_007_199_254_740_993_i64}))];
    let reply = answer_to(&wide, answers.iter(), false, 4);
    let expected = [("id".to_owned(), Given::Integer(9_007_199_254_740_993))];
    assert_eq!(reply, Some(ElicitationAnswer::Accept(expected.into())));
}

fn tagged(min_items: Option<u64>, max_items: Option<u64>) -> Form {
    let input = Input::Choices {
        options: choices(),
        min_items,
        max_items,
        default: Vec::new(),
    };
    form(vec![field("tags", false, input)])
}

#[test]
fn an_answer_off_the_pattern_or_beyond_the_item_bounds_declines() {
    let cases = [
        (deploy(), json!({"count": 2, "why": "Not lower"})),
        (tagged(None, Some(1)), json!({"tags": ["eu", "us"]})),
        (tagged(Some(2), None), json!({"tags": ["eu"]})),
        (tagged(None, None), json!({"tags": ["mars"]})),
    ];
    for (form, values) in cases {
        let answers = [answer(4, SUBMIT, values.clone())];
        let reply = answer_to(&form, answers.iter(), false, 4);
        assert_eq!(reply, Some(ElicitationAnswer::Decline), "{values}");
    }
}

#[test]
fn the_form_refuses_a_text_off_its_pattern() {
    let (_, post) = question("Deploy?", &deploy());
    let surface = post.ui.expect("the question offers a surface");
    let given = json!({"count": "2", "why": "Not lower"});
    let refused = surface.resolve(SUBMIT, given.as_object().cloned().unwrap_or_default());
    assert!(
        refused.is_err(),
        "a reason off the pattern must be refused: {refused:?}"
    );
}

#[test]
fn an_optional_multi_select_left_empty_is_left_out() {
    let tags = tagged(Some(1), None);
    let (_, post) = question("Tags?", &tags);
    let surface = post.ui.expect("the question offers a surface");
    let empty = surface.resolve(SUBMIT, serde_json::Map::new());
    assert!(empty.is_ok(), "{empty:?}");
    let answers = [answer(4, SUBMIT, json!({"tags": []}))];
    let reply = answer_to(&tags, answers.iter(), false, 4);
    assert_eq!(reply, Some(ElicitationAnswer::Accept(BTreeMap::new())));
}

#[test]
fn a_multi_select_of_at_most_one_offers_one_choice() {
    let (_, post) = question("Tag?", &tagged(None, Some(1)));
    let surface = post.ui.expect("the question offers a surface");
    let text = serde_json::to_string(&surface).unwrap_or_default();
    assert!(text.contains("mutuallyExclusive"), "{text}");
}

#[test]
fn an_optional_text_left_empty_is_left_out() {
    let input = Input::Text {
        min_length: Some(1),
        max_length: None,
        pattern: None,
        email: false,
        default: None,
    };
    let note = form(vec![field("note", false, input)]);
    let answers = [answer(4, SUBMIT, json!({"note": ""}))];
    let reply = answer_to(&note, answers.iter(), false, 4);
    assert_eq!(reply, Some(ElicitationAnswer::Accept(BTreeMap::new())));
}

fn patterned(pattern: String) -> Form {
    let input = Input::Text {
        min_length: None,
        max_length: None,
        pattern: Some(pattern),
        email: false,
        default: None,
    };
    form(vec![field("code", true, input)])
}

#[test]
fn a_form_whose_pattern_shoal_cannot_run_is_not_asked() {
    let long = patterned(format!("^{}$", "a".repeat(256)));
    assert!(!askable(&long));
    assert!(askable(&patterned("^[a-z]+$".into())));
    let answers = [answer(4, SUBMIT, json!({"code": "b"}))];
    let reply = answer_to(&long, answers.iter(), false, 4);
    assert_eq!(reply, Some(ElicitationAnswer::Decline));
}

#[test]
fn a_required_field_whose_schema_allows_it_may_be_empty() {
    let text = Input::Text {
        min_length: None,
        max_length: None,
        pattern: None,
        email: false,
        default: None,
    };
    let tags = Input::Choices {
        options: choices(),
        min_items: None,
        max_items: None,
        default: Vec::new(),
    };
    let form = form(vec![field("note", true, text), field("tags", true, tags)]);
    let (_, post) = question("Anything?", &form);
    let surface = post.ui.expect("the question offers a surface");
    let given = json!({"note": "", "tags": []});
    let resolved = surface.resolve(SUBMIT, given.as_object().cloned().unwrap_or_default());
    assert!(resolved.is_ok(), "{resolved:?}");
    let answers = [answer(4, SUBMIT, given)];
    let reply = answer_to(&form, answers.iter(), false, 4);
    let expected = [
        ("note".to_owned(), Given::Text(String::new())),
        ("tags".to_owned(), Given::Texts(Vec::new())),
    ];
    assert_eq!(reply, Some(ElicitationAnswer::Accept(expected.into())));
}
