//! An ACP agent's elicitation as a question thread to its coordinator: the
//! post that asks it, and the answer a reply there gives.
use std::collections::BTreeMap;

use serde_json::{Value, json};
use shoal_acp::{ElicitationAnswer, Field, Form, Input};
use shoal_protocol::{
    surfaces::{CATALOG_ID, Surface, VERSION, pattern_matches},
    threads::{Answer, NewPost, Thread},
};

/// The action of the form's surface that sends the values entered.
const SUBMIT: &str = "submit";
/// The action that declines to answer.
const DECLINE: &str = "decline";

/// The most characters of the agent's message that a thread's name shows.
const NAME_CHARS: usize = 80;

/// Whether Shoal can check every pattern of `form`'s fields, which a form
/// it asks needs.
pub(super) fn askable(form: &Form) -> bool {
    form.fields.iter().all(|field| match &field.input {
        Input::Text {
            pattern: Some(pattern),
            ..
        } => pattern_matches(pattern, "").is_some(),
        _ => true,
    })
}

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
    let label = label(field);
    let mut component = match &field.input {
        Input::Text { .. } => json!({"component": "TextField"}),
        Input::Number { .. } | Input::Integer { .. } => {
            json!({"component": "TextField", "variant": "number"})
        }
        Input::Boolean { .. } => json!({"component": "CheckBox"}),
        Input::Choice { options, .. } => json!({"component": "ChoicePicker",
            "variant": "mutuallyExclusive", "options": picker_options(options)}),
        Input::Choices {
            options, max_items, ..
        } => {
            let variant = match max_items {
                Some(1) => "mutuallyExclusive",
                _ => "multipleSelection",
            };
            json!({"component": "ChoicePicker", "variant": variant,
                "options": picker_options(options)})
        }
    };
    component["id"] = json!(id);
    component["label"] = json!(label);
    component["value"] = path.clone();
    let checks = checks::checks(field, &label, path);
    if !checks.is_empty() {
        component["@checks"] = Value::Array(checks);
    }
    component
}

/// The label of `field`'s input: its title or key, its description, and
/// how many options a multi-select takes.
fn label(field: &Field) -> String {
    let mut label = field.title.clone().unwrap_or_else(|| field.key.clone());
    if let Some(description) = &field.description {
        label = format!("{label}: {description}");
    }
    if let Input::Choices {
        min_items,
        max_items,
        ..
    } = &field.input
        && let Some(hint) = checks::count_hint(*min_items, *max_items)
    {
        label = format!("{label} ({hint})");
    }
    label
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

/// The post that answers a reply which gives the form no answer: the
/// agent reads nothing else.
pub(super) fn reminder() -> NewPost {
    NewPost {
        text: "The agent reads only the form's answer. Answer or decline the form above.".into(),
        ui: None,
        answer: None,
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
    if action != SUBMIT || !checked(form, values) {
        return ElicitationAnswer::Decline;
    }
    let mut entered = BTreeMap::new();
    for field in &form.fields {
        let given = (values.get(&field.key)).filter(|given| match field.required {
            true => !given.is_null(),
            false => !left_empty(given),
        });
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

/// Whether `values` pass the checks of `form`'s surface, as Shoal checked
/// them when the answer was given.
fn checked(form: &Form, values: &serde_json::Map<String, Value>) -> bool {
    form_surface(form).resolve(SUBMIT, values.clone()).is_ok()
}

/// Whether `given` leaves its field empty.
fn left_empty(given: &Value) -> bool {
    match given {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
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
            pattern,
            ..
        } => {
            let text = entered.as_str()?;
            let length = u32::try_from(text.chars().count()).ok()?;
            let matches = (pattern.as_deref())
                .is_none_or(|pattern| pattern_matches(pattern, text) == Some(true));
            let valid = matches && within(length, *min_length, *max_length);
            valid.then(|| Given::Text(text.to_owned()))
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
        Input::Choices {
            options,
            min_items,
            max_items,
            ..
        } => {
            let chosen = chosen(options, entered)?;
            let count = u64::try_from(chosen.len()).ok()?;
            within(count, *min_items, *max_items).then_some(Given::Texts(chosen))
        }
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

mod checks;

#[cfg(test)]
mod tests;
