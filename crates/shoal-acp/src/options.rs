use agent_client_protocol::v1::schema::{
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOptions,
};

/// A config option of a session that takes one of several values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigOption {
    pub id: String,
    pub category: Option<OptionCategory>,
    pub values: Vec<OptionValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionCategory {
    Model,
    ThoughtLevel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionValue {
    pub id: String,
    pub name: String,
}

impl ConfigOption {
    /// The value whose ID or name is `wanted`, ignoring case.
    pub fn value(&self, wanted: &str) -> Option<&OptionValue> {
        let matches = |text: &str| text.eq_ignore_ascii_case(wanted);
        (self.values.iter()).find(|value| matches(&value.id) || matches(&value.name))
    }
}

/// The options among `advertised` that take one of several values.
pub(crate) fn select_options(advertised: Option<Vec<SessionConfigOption>>) -> Vec<ConfigOption> {
    (advertised.into_iter().flatten())
        .filter_map(select_option)
        .collect()
}

fn select_option(option: SessionConfigOption) -> Option<ConfigOption> {
    let SessionConfigKind::Select(select) = option.kind else {
        return None;
    };
    let values = match select.options {
        SessionConfigSelectOptions::Ungrouped(values) => values,
        SessionConfigSelectOptions::Grouped(groups) => {
            groups.into_iter().flat_map(|group| group.options).collect()
        }
        _ => Vec::new(),
    };
    let category = match option.category {
        Some(SessionConfigOptionCategory::Model) => Some(OptionCategory::Model),
        Some(SessionConfigOptionCategory::ThoughtLevel) => Some(OptionCategory::ThoughtLevel),
        _ => None,
    };
    Some(ConfigOption {
        id: option.id.0.to_string(),
        category,
        values: (values.into_iter())
            .map(|value| OptionValue {
                id: value.value.0.to_string(),
                name: value.name,
            })
            .collect(),
    })
}
