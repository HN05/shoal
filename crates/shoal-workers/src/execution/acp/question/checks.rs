use serde_json::{Value, json};
use shoal_acp::{Field, Input};

/// The checks of the input for `field`, labelled `label`, whose value is
/// at `path`: that a required one is filled where its schema refuses an
/// empty value, and that a value entered keeps to the field's bounds,
/// pattern and format.
pub(super) fn checks(field: &Field, label: &str, path: &Value) -> Vec<Value> {
    let required = field.required;
    let filled = json!({"@call": "required", "args": {"value": path}});
    let mut checks = Vec::new();
    if required && !accepts_empty(&field.input) {
        checks.push(json!({"condition": filled, "message": format!("{label} is required.")}));
    }
    for (condition, problem) in constraints(&field.input, path) {
        let condition = match required {
            true => condition,
            false => {
                let empty = json!({"@call": "not", "args": {"value": filled}});
                json!({"@call": "or", "args": {"values": [empty, condition]}})
            }
        };
        checks.push(json!({"condition": condition, "message": format!("{label} {problem}.")}));
    }
    checks
}

/// Whether the schema of `input` accepts the empty value an untouched input
/// gives, as a box that stays unticked, a text without a least length and a
/// multi-select without a least count do. A required field still has to be
/// present, which an untouched input is.
fn accepts_empty(input: &Input) -> bool {
    match input {
        Input::Boolean { .. } => true,
        Input::Text { min_length, .. } => min_length.unwrap_or(0) == 0,
        Input::Choices { min_items, .. } => min_items.unwrap_or(0) == 0,
        Input::Number { .. } | Input::Integer { .. } | Input::Choice { .. } => false,
    }
}

/// The calls that check what `input` constrains of a value at `path`,
/// each with the problem its failure names.
fn constraints(input: &Input, path: &Value) -> Vec<(Value, &'static str)> {
    let call = |function: &str, mut args: serde_json::Map<String, Value>| {
        args.insert("value".into(), path.clone());
        json!({"@call": function, "args": args})
    };
    let mut constraints = Vec::new();
    let bounded = match input {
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
    if let Some((function, args)) = bounded {
        constraints.push((call(function, args), "is out of range"));
    }
    if let Input::Text { pattern, email, .. } = input {
        if let Some(pattern) = pattern {
            let args = json!({"pattern": pattern});
            let args = args.as_object().cloned().unwrap_or_default();
            constraints.push((call("regex", args), "does not match the expected format"));
        }
        if *email {
            constraints.push((
                call("email", serde_json::Map::new()),
                "is not an email address",
            ));
        }
    }
    constraints
}

/// The check function `function` with the arguments of the bounds that
/// are set; none where neither is.
fn bounds(
    function: &str,
    min: Option<f64>,
    max: Option<f64>,
) -> Option<(&str, serde_json::Map<String, Value>)> {
    let mut args = serde_json::Map::new();
    if let Some(min) = min {
        args.insert("min".into(), json!(min));
    }
    if let Some(max) = max {
        args.insert("max".into(), json!(max));
    }
    (!args.is_empty()).then_some((function, args))
}

/// What a label adds to say how many of a multi-select's options it takes;
/// none where its bounds allow any number.
pub(super) fn count_hint(min_items: Option<u64>, max_items: Option<u64>) -> Option<String> {
    match (min_items.filter(|min| *min > 0), max_items) {
        (Some(min), Some(max)) if min == max => Some(format!("choose {min}")),
        (Some(min), Some(max)) => Some(format!("choose {min} to {max}")),
        (Some(min), None) => Some(format!("choose at least {min}")),
        (None, Some(max)) => Some(format!("choose at most {max}")),
        (None, None) => None,
    }
}
