use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(bound(deserialize = "H: Deserialize<'de>, E: Deserialize<'de>"))]
pub struct Grouped<H, E> {
    #[serde(flatten)]
    pub here: Option<H>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<E>,
}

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
