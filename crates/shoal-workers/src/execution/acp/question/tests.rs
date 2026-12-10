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
            Input::Number {
                integer: true,
                minimum: None,
                maximum: None,
                default: None,
            },
        ),
        field("notify", false, Input::Boolean { default: None }),
        field("why", false, Input::Text { default: None }),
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
        answer(4, SUBMIT, json!({"count": 3.0, "notify": true, "why": ""})),
    ];
    let reply = answer_to(&deploy(), answers.iter(), false, 4);
    let expected = [
        ("count".to_owned(), Given::Integer(3)),
        ("notify".to_owned(), Given::Boolean(true)),
        ("why".to_owned(), Given::Text(String::new())),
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
