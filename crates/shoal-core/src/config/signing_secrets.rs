use std::collections::BTreeSet;

#[derive(Debug, Clone)]
pub enum Exclusions {
    Named(BTreeSet<String>),
    All,
}

impl Default for Exclusions {
    fn default() -> Self {
        Self::Named(BTreeSet::new())
    }
}

impl Exclusions {
    pub(crate) fn read(values: &toml::Value) -> Self {
        let Some(triggers) = values.get("triggers") else {
            return Self::default();
        };
        let Some(triggers) = triggers.as_table() else {
            return Self::All;
        };
        let mut names = BTreeSet::new();
        for trigger in triggers.values() {
            let Some(trigger) = trigger.as_table() else {
                return Self::All;
            };
            if let Some(secret) = trigger.get("secret") {
                let Some(secret) = secret.as_str() else {
                    return Self::All;
                };
                names.insert(secret.to_owned());
            }
        }
        Self::Named(names)
    }

    pub(crate) fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Named(mut names), Self::Named(other)) => {
                names.extend(other);
                Self::Named(names)
            }
            _ => Self::All,
        }
    }

    pub fn withheld(&self, secrets: &crate::secrets::Secrets) -> BTreeSet<String> {
        match self {
            Self::Named(names) => names.clone(),
            Self::All => secrets.keys().cloned().collect(),
        }
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        match self {
            Self::Named(names) => names.contains(name),
            Self::All => true,
        }
    }
}
