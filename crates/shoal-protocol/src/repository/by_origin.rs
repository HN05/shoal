//! One entry per repository among the registrations of the hub's machines,
//! which match by the key [`super::url_key`] gives their origin.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The registrations of one repository: this machine's, if it has one, and
/// the other machines'. Its JSON is this machine's registration's, with the
/// other machines' as `elsewhere`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(bound(deserialize = "H: Deserialize<'de>, E: Deserialize<'de>"))]
pub struct Grouped<H, E> {
    #[serde(flatten)]
    pub here: Option<H>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<E>,
}

/// One entry for each of this machine's registrations, with the other
/// machines' registrations of its origin, then one for each origin only
/// other machines register, in the order `elsewhere` first names it. Each
/// registration comes with the key of its origin, such as
/// [`super::url_key`] gives; one without an origin is an entry of its own.
pub fn by_origin<H, E, K: PartialEq>(
    here: impl IntoIterator<Item = (H, Option<K>)>,
    elsewhere: impl IntoIterator<Item = (E, Option<K>)>,
) -> Vec<Grouped<H, E>> {
    let mut entries: Vec<(Option<K>, Grouped<H, E>)> = (here.into_iter())
        .map(|(here, key)| {
            let entry = Grouped {
                here: Some(here),
                elsewhere: Vec::new(),
            };
            (key, entry)
        })
        .collect();
    for (registration, key) in elsewhere {
        let same = (key.as_ref())
            .and_then(|key| (entries.iter()).position(|(other, _)| other.as_ref() == Some(key)));
        match same {
            Some(index) => entries[index].1.elsewhere.push(registration),
            None => entries.push((
                key,
                Grouped {
                    here: None,
                    elsewhere: vec![registration],
                },
            )),
        }
    }
    entries.into_iter().map(|(_, entry)| entry).collect()
}

#[cfg(test)]
mod tests;
