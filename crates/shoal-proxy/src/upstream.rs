use anyhow::{Context, Result, ensure};
use hyper::{Uri, header::HeaderValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    scheme: String,
    authority: String,
    prefix: String,
    key: Option<HeaderValue>,
}

impl Upstream {
    pub fn parse(url: &str) -> Result<Self> {
        let uri: Uri = url
            .parse()
            .with_context(|| format!("invalid upstream URL {url:?}"))?;
        let scheme = uri
            .scheme_str()
            .context("upstream URL needs http:// or https://")?;
        ensure!(
            scheme == "http" || scheme == "https",
            "upstream URL needs http:// or https://, not {scheme}://"
        );
        ensure!(
            uri.query().is_none(),
            "upstream URL {url:?} must not have a query"
        );
        let authority = uri.authority().context("upstream URL needs a host")?;
        Ok(Self {
            scheme: scheme.to_owned(),
            authority: authority.as_str().to_owned(),
            prefix: uri.path().trim_end_matches('/').to_owned(),
            key: None,
        })
    }

    pub fn with_key(mut self, key: &str) -> Result<Self> {
        let mut value = HeaderValue::from_str(&format!("Bearer {key}"))
            .ok()
            .filter(|_| !key.is_empty())
            .context("an upstream key must be visible ASCII text")?;
        value.set_sensitive(true);
        self.key = Some(value);
        Ok(self)
    }

    pub(crate) fn key(&self) -> Option<&HeaderValue> {
        self.key.as_ref()
    }

    pub(crate) fn authority(&self) -> &str {
        &self.authority
    }

    pub(crate) fn join(&self, path_and_query: &str) -> Result<Uri> {
        let path = if path_and_query.starts_with('/') {
            path_and_query.to_owned()
        } else {
            format!("/{path_and_query}")
        };
        format!("{}://{}{}{path}", self.scheme, self.authority, self.prefix)
            .parse()
            .context("build the upstream request URI")
    }
}

#[cfg(test)]
mod tests;
