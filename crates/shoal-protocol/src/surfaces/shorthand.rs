use serde_json::{Value, json};

use super::{CATALOG_ID, Surface, VERSION};

type Part = (String, Vec<Value>);

impl Surface {
    pub fn choices(choices: &[String], recommended: Option<&str>, reason: Option<&str>) -> Self {
        let marked = recommended.and_then(|recommended| marked(choices, recommended));
        let unmarked = recommended.filter(|_| marked.is_none());
        let mut parts: Vec<Part> = (1..)
            .zip(choices)
            .map(|(number, choice)| button(&number.to_string(), choice, marked == Some(number)))
            .collect();
        parts.extend(unmarked.map(|text| note("recommendation", format!("Recommended: {text}"))));
        parts.extend(reason.map(|reason| note("reason", format!("Reason: {reason}"))));
        column(parts)
    }

    /// A surface offering one button per action of `actions`, each with
    /// its label, whose answer names the action.
    pub fn buttons(actions: &[(&str, &str)]) -> Self {
        let parts = (actions.iter())
            .map(|(action, label)| button(action, label, false))
            .collect();
        column(parts)
    }

    pub fn marked_choice(choices: &[String], recommended: &str) -> Option<usize> {
        marked(choices, recommended)
    }
}

fn marked(choices: &[String], recommended: &str) -> Option<usize> {
    (1..).zip(choices).find_map(|(number, choice)| {
        (choice == recommended || number.to_string() == recommended).then_some(number)
    })
}

fn button(action: &str, choice: &str, recommended: bool) -> Part {
    let (id, label) = (format!("choice-{action}"), format!("choice-{action}-label"));
    let variant = if recommended { "primary" } else { "default" };
    let components = vec![
        json!({
            "id": id, "component": "Button", "child": label, "variant": variant,
            "action": {"event": {"name": action}},
        }),
        json!({"id": label, "component": "Text", "text": choice}),
    ];
    (id, components)
}

fn note(id: &str, text: String) -> Part {
    let component = json!({"id": id, "component": "Text", "text": text, "variant": "caption"});
    (id.to_owned(), vec![component])
}

fn column(parts: Vec<Part>) -> Surface {
    let (children, parts): (Vec<String>, Vec<Vec<Value>>) = parts.into_iter().unzip();
    let root = json!({"id": "root", "component": "Column", "children": children});
    let components: Vec<Value> = std::iter::once(root)
        .chain(parts.into_iter().flatten())
        .collect();
    Surface(json!({
        "version": VERSION,
        "createSurface": {
            "surfaceId": "choices",
            "catalogId": CATALOG_ID,
            "components": components,
        },
    }))
}
