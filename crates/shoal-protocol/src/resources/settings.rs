use super::{PoolConfig, ResourceConfig};
use crate::labels::Labels;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum Configured {
    Labels {
        labels: Labels,
    },
    Spec {
        #[serde(default, skip_serializing_if = "Labels::is_empty")]
        labels: Labels,
        #[serde(flatten)]
        settings: ResourceConfig,
    },
}

impl Configured {
    pub fn labels(&self) -> &Labels {
        match self {
            Self::Labels { labels } | Self::Spec { labels, .. } => labels,
        }
    }

    pub fn settings(&self) -> ResourceConfig {
        match self {
            Self::Labels { .. } => ResourceConfig::default(),
            Self::Spec { settings, .. } => settings.clone(),
        }
    }

    fn extend(&mut self, extra: &Labels) {
        let (Self::Labels { labels } | Self::Spec { labels, .. }) = self;
        labels.extend(extra.iter().cloned());
    }
}

pub trait Layered {
    fn over(self, lower: &Self) -> Self;
}

impl Layered for Configured {
    fn over(mut self, lower: &Self) -> Self {
        if let Self::Labels { labels } = self {
            let mut result = lower.clone();
            result.extend(&labels);
            return result;
        }
        self.extend(lower.labels());
        self
    }
}

impl Layered for PoolConfig {
    fn over(mut self, lower: &Self) -> Self {
        if self.capacity.is_none()
            && self.reason.is_none()
            && !self.resources.is_empty()
            && self
                .resources
                .values()
                .all(|value| matches!(value, Configured::Labels { .. }))
        {
            let mut result = lower.clone();
            merge(&mut result.resources, self.resources);
            return result;
        }
        for (name, resource) in &mut self.resources {
            if let Some(base) = lower.resources.get(name) {
                *resource = resource.clone().over(base);
            }
        }
        self
    }
}

pub fn merge<T: Layered>(base: &mut BTreeMap<String, T>, top: BTreeMap<String, T>) {
    for (name, mut entry) in top {
        if let Some(lower) = base.get(&name) {
            entry = entry.over(lower);
        }
        base.insert(name, entry);
    }
}

impl<'de> Deserialize<'de> for Configured {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let mut fields = serde_json::Map::deserialize(input)?;
        let labels = fields
            .remove("labels")
            .map(Labels::deserialize)
            .transpose()
            .map_err(D::Error::custom)?;
        if fields.is_empty()
            && let Some(labels) = labels
        {
            return Ok(Self::Labels { labels });
        }
        let settings = ResourceConfig::deserialize(serde_json::Value::Object(fields))
            .map_err(D::Error::custom)?;
        Ok(Self::Spec {
            labels: labels.unwrap_or_default(),
            settings,
        })
    }
}

#[cfg(test)]
mod tests;
