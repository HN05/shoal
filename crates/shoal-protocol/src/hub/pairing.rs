use std::{fmt, str::FromStr};

use anyhow::{Context as _, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::text_key;

use super::{Fingerprint, HubUrl};
use crate::time::UnixTime;

const PATH: &str = "/pair";

pub const INSTALL_PATH: &str = "/install";

/// The hub's URL, its key's fingerprint and the single-use code, written as
/// `<url>/pair#code=<code>&key=<fingerprint>`. The fragment never reaches a
/// server, so neither the code nor the fingerprint passes through a proxy's
/// logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub url: HubUrl,
    pub key: Fingerprint,
    pub code: String,
}

impl fmt::Display for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { url, key, code } = self;
        write!(f, "{url}{PATH}#code={code}&key={key}")
    }
}

impl FromStr for PairingCode {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let invalid = || {
            format!(
                "{text} is not a pairing code: the code is the whole URL shoal network pair printed, in quotes, as in shoal network join '<hub url>{PATH}#code=…&key=…'"
            )
        };
        let (page, fragment) = text.split_once('#').with_context(invalid)?;
        let url = page.strip_suffix(PATH).with_context(invalid)?;
        let (mut code, mut key) = (None, None);
        for field in fragment.split('&') {
            match field.split_once('=') {
                Some(("code", value)) => code = Some(value.to_owned()),
                Some(("key", value)) => key = Some(value.parse()?),
                _ => {}
            }
        }
        let code = code.filter(|code| !code.is_empty()).with_context(invalid)?;
        ensure!(
            code.chars().all(|c| c.is_ascii_alphanumeric()),
            "{}",
            invalid()
        );
        Ok(Self {
            url: url.parse()?,
            key: key.with_context(invalid)?,
            code,
        })
    }
}

impl PairingCode {
    pub fn join_command(&self) -> String {
        format!("shoal network join {}", quoted(&self.to_string()))
    }

    pub fn installer(&self) -> String {
        let script = quoted(&format!("{}{INSTALL_PATH}", self.url));
        format!(
            "curl -fsSL {script} | sh -s -- {}",
            quoted(&self.to_string())
        )
    }
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

text_key!(PairingCode);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Pairing {
    pub code: PairingCode,
    pub expires_at: UnixTime,
}
