use anyhow::Result;

use super::*;
use crate::config::proxies::{routes, validate};

fn parse(text: &str) -> Result<crate::config::Config> {
    let config = crate::config::Config::from_toml(text)?;
    validate(&config.machine.proxies)?;
    config.resolve(&Default::default())?;
    Ok(config)
}

#[test]
fn tools_and_their_profiles_reach_the_upstream_of_the_proxy_they_name() {
    let config = parse(
        "[machine.proxies.cliproxy]\nupstream = 'http://127.0.0.1:8317'\n\
         \n[agents.profiles.claude-fast]\nbase = 'claude'\n[agents.profiles.claude]\nproxy = 'cliproxy'",
    )
    .unwrap();
    let routes = routes(&config.tools().unwrap(), &config.machine.proxies);
    let upstream = |name: &str| routes[name].upstream.clone();
    assert_eq!(upstream("claude").as_deref(), Some("http://127.0.0.1:8317"));
    assert_eq!(
        upstream("claude-fast").as_deref(),
        Some("http://127.0.0.1:8317")
    );
    assert!(!routes.contains_key("codex"));
    for text in [
        "[agents.profiles.claude]\nproxy = 'missing'\n",
        "[agents.profiles.notes]\nproxy = 'retry'\n",
        "[machine.proxies.retry]\n",
        "[machine.proxies.none]\nupstream = 'http://host'\n",
        "[machine.proxies.local]\nupstream = 'ftp://host'\n",
        "[machine.proxies.local]\nkey = 'sk-gateway'\n",
        "[machine.proxies.local]\nupstream = 'http://host'\nkey = 'two words'\n",
        "[machine.proxies.local]\nupstream = 'http://host'\nkey = { env = 'A-B' }\n",
        "[machine.proxies.local]\nupstream = 'http://host'\nkey = { cmd = [] }\n",
        "[machine.proxies.local]\nupstream = 'http://host'\nkey = { file = 'key' }\n",
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
}

#[test]
fn claude_codes_agents_go_through_the_retry_proxy_unless_config_names_another() {
    let config = parse(
        "[machine.proxies.cliproxy]\nupstream = 'http://127.0.0.1:8317'\nkey = 'sk-gateway'\n\
         [agents.profiles.claude-direct]\nbase = 'claude'\n\
         [agents.profiles.codex-fast]\nbase = 'codex'\n",
    )
    .unwrap();
    let routes = routes(&config.tools().unwrap(), &config.machine.proxies);
    for name in ["claude", "claude-direct"] {
        assert_eq!(routes[name].route(), Route::OwnLogin, "{name}");
    }
    for name in ["codex", "codex-fast", "pi"] {
        assert!(!routes.contains_key(name), "{name}");
    }
}

#[test]
fn a_profile_replaces_or_turns_off_the_proxy_its_base_names() {
    let config = parse(
        "[machine.proxies.cliproxy]\nupstream = 'http://127.0.0.1:8317'\nkey = 'sk-gateway'\n\
         [agents.profiles.claude]\nproxy = 'cliproxy'\n\
         [agents.profiles.claude-fast]\nbase = 'claude'\n\
         [agents.profiles.claude-fable]\nbase = 'claude'\nproxy = 'retry'\n\
         [agents.profiles.claude-off]\nbase = 'claude'\nproxy = 'none'\n\
         [agents.profiles.codex]\nproxy = 'retry'\n",
    )
    .unwrap();
    let routes = routes(&config.tools().unwrap(), &config.machine.proxies);
    let keyed = Route::Keyed {
        upstream: "http://127.0.0.1:8317".into(),
    };
    assert_eq!(routes["claude"].route(), keyed);
    assert_eq!(routes["claude-fast"].route(), keyed);
    assert_eq!(routes["claude-fable"].route(), Route::OwnLogin);
    assert!(!routes.contains_key("claude-off"));
    assert_eq!(routes["codex"].route(), Route::OwnLogin);
}

#[test]
fn an_upstream_the_proxy_cannot_reach_is_refused_by_its_key() {
    for upstream in ["https://", "https://h/?q=1"] {
        let text = format!("[machine.proxies.local]\nupstream = '{upstream}'\n");
        let error = parse(&text).unwrap_err().to_string();
        assert!(error.contains("machine.proxies.local.upstream"), "{error}");
    }
}

#[test]
fn a_proxy_codex_names_takes_a_server_root_rather_than_codexs_api_url() {
    let with = |upstream: &str, agent: &str| {
        let text = format!(
            "agents.profiles.codex-fast.base = 'codex'\nagents.profiles.{agent}.proxy = 'p'\n\
             [machine.proxies.p]\nupstream = '{upstream}'\n"
        );
        parse(&text)
    };
    for upstream in [
        "http://127.0.0.1:8317/v1",
        "http://127.0.0.1:8317/v1/",
        "https://api.openai.com/v1",
        "https://chatgpt.com/backend-api/codex",
    ] {
        for agent in ["codex", "codex-fast"] {
            let error = with(upstream, agent).unwrap_err().to_string();
            assert!(error.contains("machine.proxies.p.upstream"), "{error}");
        }
        // Claude names the version in its requests' own paths.
        assert!(with(upstream, "claude").is_ok(), "{upstream}");
    }
    for upstream in ["http://127.0.0.1:8317", "https://gateway.example/api/v10"] {
        assert!(with(upstream, "codex").is_ok(), "{upstream}");
    }
}

#[tokio::test]
async fn a_proxy_key_is_written_out_read_from_the_agents_environment_or_fetched() {
    let config = parse(
        "[machine.proxies.raw]\nupstream = 'http://host'\nkey = 'sk-raw'\n\
         [machine.proxies.env]\nupstream = 'http://host'\nkey = { env = 'CLIPROXY_KEY' }\n\
         [machine.proxies.cmd]\nupstream = 'http://host'\nkey = { cmd = ['echo', 'sk-cmd'] }\n",
    )
    .unwrap();
    let key = |name: &str| config.machine.proxies[name].key.clone().unwrap();
    let set = |name: &str| (name == "CLIPROXY_KEY").then(|| "sk-env".into());
    assert_eq!(
        crate::value::resolve(&key("raw"), set).await.unwrap(),
        "sk-raw"
    );
    assert_eq!(
        crate::value::resolve(&key("env"), set).await.unwrap(),
        "sk-env"
    );
    assert_eq!(
        crate::value::resolve(&key("cmd"), set).await.unwrap(),
        "sk-cmd"
    );
    let printed = format!("{:?}", config.machine.proxies["raw"]);
    assert!(!printed.contains("sk-raw"), "{printed}");
}

#[test]
fn agents_name_the_key_in_the_header_the_proxy_reads() {
    assert_eq!(KEY_HEADER, shoal_proxy::CLIENT_KEY_HEADER);
}

#[test]
fn only_a_proxy_with_an_upstream_and_a_key_sends_its_own_login() {
    let route = |table: &str| parse(table).unwrap().machine.proxies["local"].route();
    assert_eq!(
        route("[machine.proxies.local]\nupstream = 'http://host'\nkey = 'sk-gateway'\n"),
        Route::Keyed {
            upstream: "http://host".into()
        }
    );
    assert_eq!(
        route("[machine.proxies.local]\nupstream = 'http://host'\n"),
        Route::OwnLogin
    );
    assert_eq!(route("[machine.proxies.local]\n"), Route::OwnLogin);
}
