use std::collections::BTreeMap;

use anyhow::{Result, ensure};

use crate::proxy::{Choice, Proxy};

pub(crate) type Proxies = BTreeMap<String, Proxy>;

pub(crate) fn validate(proxies: &Proxies) -> Result<()> {
    for (name, proxy) in proxies {
        crate::validate::name("proxy", name)?;
        ensure!(
            !Choice::BUILT_IN.contains(&name.as_str()),
            "machine.proxies.{name}: {name:?} is a built-in proxy; name the entry otherwise"
        );
        proxy.validate(name)?;
    }
    Ok(())
}

pub(crate) fn validate_references(agents: &crate::ai::Agents, proxies: &Proxies) -> Result<()> {
    for (path, agent) in agents.entries() {
        if let Some(proxy) = agent.proxy.as_ref().and_then(Choice::entry) {
            crate::config_error::key(
                &format!("{path}.proxy"),
                (|| {
                    ensure!(
                        proxies.contains_key(proxy),
                        "{path}.proxy names {proxy:?}, which no [machine.proxies.{proxy}] defines"
                    );
                    Ok(())
                })(),
            )?;
        }
    }
    Ok(())
}

/// No Codex tool names a proxy whose `upstream` is Codex's own API URL
/// rather than a server root: Codex's requests reach the upstream under
/// `/v1`, so such an upstream would get it twice, or a path ChatGPT lacks.
pub(crate) fn validate_routes(tools: &crate::ai::Tools, proxies: &Proxies) -> Result<()> {
    let codex = tools
        .values()
        .filter(|tool| tool.integration == crate::ai::IntegrationKind::Codex);
    for proxy in codex.filter_map(|tool| tool.proxy.entry()) {
        let Some(upstream) = proxies.get(proxy).and_then(|proxy| proxy.upstream.as_ref()) else {
            continue;
        };
        ensure!(
            !is_codex_api(upstream),
            "machine.proxies.{proxy}.upstream {upstream:?} is Codex's API URL; change it to \
             the server root, which Codex reaches under /v1, or remove it"
        );
    }
    Ok(())
}

/// Whether `url` is an OpenAI-compatible API URL, which ends in `/v1`, or
/// ChatGPT's, rather than a server root.
fn is_codex_api(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    let path = path.trim_end_matches('/');
    host.eq_ignore_ascii_case("chatgpt.com") || path == "v1" || path.ends_with("/v1")
}

pub(crate) fn routes(tools: &crate::ai::Tools, proxies: &Proxies) -> BTreeMap<String, Proxy> {
    tools
        .values()
        .filter_map(|tool| Some((tool.name.clone(), tool.proxy.proxy(proxies)?)))
        .collect()
}
