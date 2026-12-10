//! An ACP agent's elicitation as a question thread to its coordinator: the
//! post that asks it, and the answer a reply there gives.
use std::collections::BTreeMap;

use serde_json::{Value, json};
use shoal_acp::{ElicitationAnswer, Field, Form, Input};
use shoal_protocol::{
    surfaces::{CATALOG_ID, Surface, VERSION},
    threads::{Answer, NewPost, Thread},
};

/// The action of the form's surface that sends the values entered.
const SUBMIT: &str = "submit";
/// The action that declines to answer.
const DECLINE: &str = "decline";

/// The most characters of the agent's message that a thread's name shows.
const NAME_CHARS: usize = 80;

/// The thread's name and first post that ask for `form`, which the agent
/// asks for with `message`: one button per option where the form is a
/// single choice, else a form to fill in.
pub(super) fn question(message: &str, form: &Form) -> (String, NewPost) {
    let ui = match single_choice(form) {
        Some((options, default)) => {
            let titles: Vec<String> = options.iter().map(|option| option.title.clone()).collect();
            let recommended = default.and_then(|default| {
                let option = options.iter().find(|option| option.value == default)?;
                Some(option.title.as_str())
            });
            Surface::choices(&titles, recommended, None)
        }
        None => form_surface(form),
    };
    let post = NewPost {
        text: message.to_owned(),
        ui: Some(ui),
        answer: None,
    };
    (name(message, form), post)
}

fn name(message: &str, form: &Form) -> String {
    let named = (form.title.as_deref())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| message.lines().next().unwrap_or_default());
    match named.char_indices().nth(NAME_CHARS) {
        Some((end, _)) => format!("{}…", &named[..end]),
        None if named.trim().is_empty() => "The agent asks for input".to_owned(),
        None => named.to_owned(),
    }
}

/// The options and default of a form whose one field is a choice.
fn single_choice(form: &Form) -> Option<(&[shoal_acp::Choice], Option<&str>)> {
    match &form.fields[..] {
        [
            Field {
                input: Input::Choice { options, default },
                ..
            },
        ] => Some((options, default.as_deref())),
        _ => None,
    }
}

/// A surface with an input for each of `form`'s fields, which a required
/// one checks is filled, a button that submits them and one that declines.
fn form_surface(form: &Form) -> Surface {
    let mut components = Vec::new();
    let mut children = Vec::new();
    let mut data = serde_json::Map::new();
    let mut context = serde_json::Map::new();
    if let Some(description) = &form.description {
        children.push("description".to_owned());
        components.push(json!({"id": "description", "component": "Text", "text": description}));
    }
    for (number, field) in (1..).zip(&form.fields) {
        let id = format!("field-{number}");
        let path = json!({"@path": format!("/{number}")});
        children.push(id.clone());
        components.push(input_component(&id, field, &path));
        data.insert(number.to_string(), initial(&field.input));
        context.insert(field.key.clone(), path);
    }
    for (action, label, variant) in [
        (SUBMIT, "Submit", "primary"),
        (DECLINE, "Decline", "default"),
    ] {
        let id = format!("{action}-button");
        let child = format!("{action}-label");
        let event = match action {
            SUBMIT => json!({"name": action, "context": context}),
            _ => json!({"name": action}),
        };
        children.push(id.clone());
        components.push(json!({"id": id, "component": "Button", "child": child,
            "variant": variant, "action": {"event": event}}));
        components.push(json!({"id": child, "component": "Text", "text": label}));
    }
    components.insert(
        0,
        json!({"id": "root", "component": "Column", "children": children}),
    );
    Surface::new(json!({
        "version": VERSION,
        "createSurface": {
            "surfaceId": "form",
            "catalogId": CATALOG_ID,
            "components": components,
            "dataModel": data,
        },
    }))
}

fn input_component(id: &str, field: &Field, path: &Value) -> Value {
    let label = field.title.as_deref().unwrap_or(&field.key);
    let label = match &field.description {
        Some(description) => format!("{label}: {description}"),
        None => label.to_owned(),
    };
    let mut component = match &field.input {
        Input::Text { .. } => json!({"component": "TextField"}),
        Input::Number { .. } | Input::Integer { .. } => {
            json!({"component": "TextField", "variant": "number"})
        }
        Input::Boolean { .. } => json!({"component": "CheckBox"}),
        Input::Choice { options, .. } => json!({"component": "ChoicePicker",
            "variant": "mutuallyExclusive", "options": picker_options(options)}),
        Input::Choices { options, .. } => json!({"component": "ChoicePicker",
            "variant": "multipleSelection", "options": picker_options(options)}),
    };
    component["id"] = json!(id);
    component["label"] = json!(label);
    component["value"] = path.clone();
    let checks = checks(field, &label, path);
    if !checks.is_empty() {
        component["@checks"] = Value::Array(checks);
    }
    component
}

/// The checks of the input for `field`, labelled `label`, whose value is
/// at `path`: that a required one is filled, and that a value entered
/// keeps within the field's bounds.
fn checks(field: &Field, label: &str, path: &Value) -> Vec<Value> {
    let mut checks = Vec::new();
    if field.required && !matches!(field.input, Input::Boolean { .. }) {
        checks.push(json!({
            "condition": {"@call": "required", "args": {"value": path}},
            "message": format!("{label} is required."),
        }));
    }
    let bounded = match &field.input {
        Input::Text {
            min_length,
            max_length,
            ..
        } => bounds(
            "length",
            min_length.map(f64::from),
            max_length.map(f64::from),
        ),
        Input::Number {
            minimum, maximum, ..
        } => bounds("numeric", *minimum, *maximum),
        Input::Integer {
            minimum, maximum, ..
        } => bounds(
            "numeric",
            minimum.map(|minimum| minimum as f64),
            maximum.map(|maximum| maximum as f64),
        ),
        _ => None,
    };
    if let Some((function, mut args)) = bounded {
        args["value"] = path.clone();
        let within = json!({"@call": function, "args": args});
        let condition = match field.required {
            true => within,
            false => {
                let filled = json!({"@call": "required", "args": {"value": path}});
                let empty = json!({"@call": "not", "args": {"value": filled}});
                json!({"@call": "or", "args": {"values": [empty, within]}})
            }
        };
        checks.push(json!({
            "condition": condition,
            "message": format!("{label} is out of range."),
        }));
    }
    checks
}

/// The check function `function` with the arguments of the bounds that
/// are set; none where neither is.
fn bounds(function: &str, min: Option<f64>, max: Option<f64>) -> Option<(&str, Value)> {
    let mut args = serde_json::Map::new();
    if let Some(min) = min {
        args.insert("min".into(), json!(min));
    }
    if let Some(max) = max {
        args.insert("max".into(), json!(max));
    }
    (!args.is_empty()).then(|| (function, Value::Object(args)))
}

fn picker_options(options: &[shoal_acp::Choice]) -> Value {
    (options.iter())
        .map(|option| json!({"label": option.title, "value": option.value}))
        .collect()
}

/// The value a field's input starts with.
fn initial(input: &Input) -> Value {
    match input {
        Input::Text { default, .. } => json!(default.clone().unwrap_or_default()),
        Input::Number { default, .. } => default.map_or_else(|| json!(""), |number| json!(number)),
        Input::Integer { default, .. } => default.map_or_else(|| json!(""), |number| json!(number)),
        Input::Boolean { default } => json!(default.unwrap_or(false)),
        Input::Choice { default, .. } => json!(default.iter().collect::<Vec<_>>()),
        Input::Choices { default, .. } => json!(default),
    }
}

/// What a reply in `thread` to the question post `asked` for `form` tells
/// the agent: the answer to its post's surface; a decline once the thread
/// is resolved without one; none while it waits.
pub(super) fn reply(form: &Form, thread: &Thread, asked: i64) -> Option<ElicitationAnswer> {
    let answers = (thread.posts.iter()).filter_map(|post| post.post.answer.as_ref());
    answer_to(form, answers, thread.resolution.is_some(), asked)
}

/// [`reply`] in a thread whose posts give `answers`, which is `resolved`
/// or not.
fn answer_to<'a>(
    form: &Form,
    answers: impl DoubleEndedIterator<Item = &'a Answer>,
    resolved: bool,
    asked: i64,
) -> Option<ElicitationAnswer> {
    match answers.rev().find(|answer| answer.post == Some(asked)) {
        Some(answer) => Some(answered(form, &answer.action, &answer.values)),
        None if resolved => Some(ElicitationAnswer::Decline),
        None => None,
    }
}

/// The answer of the action `action`, whose context holds `values`.
fn answered(
    form: &Form,
    action: &str,
    values: &serde_json::Map<String, Value>,
) -> ElicitationAnswer {
    if let Some((options, _)) = single_choice(form) {
        let chosen =
            (action.parse::<usize>().ok()).and_then(|number| options.get(number.checked_sub(1)?));
        return match chosen {
            Some(option) => {
                let value = shoal_acp::Value::Text(option.value.clone());
                ElicitationAnswer::Accept([(form.fields[0].key.clone(), value)].into())
            }
            None => ElicitationAnswer::Decline,
        };
    }
    if action != SUBMIT {
        return ElicitationAnswer::Decline;
    }
    let mut entered = BTreeMap::new();
    for field in &form.fields {
        let given = (values.get(&field.key)).filter(|given| !left_empty(&field.input, given));
        match given.map(|given| value(&field.input, given)) {
            Some(Some(value)) => {
                entered.insert(field.key.clone(), value);
            }
            None if !field.required => {}
            // The agent gets no value its schema refuses.
            _ => return ElicitationAnswer::Decline,
        }
    }
    ElicitationAnswer::Accept(entered)
}

/// Whether `given` leaves a field of `input` empty.
fn left_empty(input: &Input, given: &Value) -> bool {
    match given {
        Value::Null => true,
        Value::String(text) => text.is_empty() && !matches!(input, Input::Text { .. }),
        Value::Array(items) => items.is_empty() && matches!(input, Input::Choice { .. }),
        _ => false,
    }
}

/// The value `entered` gives a field of `input`; none for one its schema
/// refuses, such as a number out of its bounds.
fn value(input: &Input, entered: &Value) -> Option<shoal_acp::Value> {
    use shoal_acp::Value as Given;
    match input {
        Input::Text {
            min_length,
            max_length,
            ..
        } => {
            let text = entered.as_str()?;
            let length = u32::try_from(text.chars().count()).ok()?;
            within(length, *min_length, *max_length).then(|| Given::Text(text.to_owned()))
        }
        Input::Number {
            minimum, maximum, ..
        } => {
            let number = (entered.as_f64()).or_else(|| entered.as_str()?.trim().parse().ok())?;
            let valid = number.is_finite() && within(number, *minimum, *maximum);
            valid.then_some(Given::Number(number))
        }
        Input::Integer {
            minimum, maximum, ..
        } => {
            let number = (entered.as_i64()).or_else(|| entered.as_str()?.trim().parse().ok())?;
            within(number, *minimum, *maximum).then_some(Given::Integer(number))
        }
        Input::Boolean { .. } => Some(Given::Boolean(entered.as_bool()?)),
        Input::Choice { options, .. } => match &chosen(options, entered)?[..] {
            [one] => Some(Given::Text(one.clone())),
            _ => None,
        },
        Input::Choices { options, .. } => Some(Given::Texts(chosen(options, entered)?)),
    }
}

/// The values of `options` that `entered` picks; none where it picks
/// anything else.
fn chosen(options: &[shoal_acp::Choice], entered: &Value) -> Option<Vec<String>> {
    (entered.as_array()?.iter())
        .map(|value| {
            let value = value.as_str()?;
            let known = options.iter().any(|option| option.value == value);
            known.then(|| value.to_owned())
        })
        .collect()
}

fn within<T: PartialOrd>(value: T, min: Option<T>, max: Option<T>) -> bool {
    min.is_none_or(|min| value >= min) && max.is_none_or(|max| value <= max)
}

#[cfg(test)]
mod tests;
