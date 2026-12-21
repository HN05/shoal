use serde::Deserialize;

shoal_states::states! {
    #[derive(Default)]
    KeepAwake: ValueEnum {
        Off => "off",
        #[default]
        Handover => "handover",
        Finish => "finish",
        Work => "work",
        Always => "always",
    }
}

impl KeepAwake {
    pub fn stops_when_away(self) -> bool {
        matches!(self, Self::Handover | Self::Finish)
    }

    pub fn deserialize_named<'de, D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let name = String::deserialize(deserializer).ok();
        let level = Self::ALL
            .iter()
            .find(|level| Some(level.as_str()) == name.as_deref());
        level.copied().ok_or_else(|| {
            let names: Vec<String> = Self::ALL
                .iter()
                .map(|level| format!("\"{level}\""))
                .collect();
            serde::de::Error::custom(format!("keep_awake takes {}", names.join(", ")))
        })
    }
}
