use super::*;
use crate::upstream_limits::standing::Met;
use shoal_protocol::executions::{AccountFingerprint, ServiceLimit};

use crate::time::UnixTime;

fn account(name: &str) -> UpstreamAccount {
    UpstreamAccount {
        upstream: "https://gateway".into(),
        account: AccountFingerprint::of_digest(name.into()),
    }
}

fn keyed(account_name: &str, model: &str) -> Key {
    Key {
        route: Route::Account(account(account_name)),
        model: Some(model.into()),
    }
}

fn own(tool: &str, model: &str) -> Key {
    Key {
        route: Route::Tool(tool.into()),
        model: Some(model.into()),
    }
}

/// Limits of `keys`, each standing until a later second.
fn standing(keys: &[Key]) -> HashMap<Key, Standing> {
    (keys.iter().enumerate())
        .map(|(index, key)| {
            let met = Met {
                limit: ServiceLimit::RateLimited,
                until: UnixTime::from_seconds(5_000 + index as i64),
                api: None,
            };
            (key.clone(), Standing { met, by: None })
        })
        .collect()
}

/// A launch of claude with `model`, through a keyed proxy whose account
/// its reports named `account`.
fn through_gateway(model: Option<&str>, account_name: Option<&str>) -> Sends {
    Sends {
        last: None,
        tool: "claude".into(),
        model: model.map(str::to_owned),
        route: ProxyRoute::Keyed {
            upstream: "https://gateway".into(),
        },
        account: account_name.map(account),
    }
}

/// The model and upstream of what holds `sends`, if anything does.
fn held(
    sends: &Sends,
    standing: &HashMap<Key, Standing>,
) -> Option<(Option<String>, Option<String>)> {
    let (key, standing) = holding(sends, standing)?;
    match held_by(key, standing, None) {
        HeldBy::UpstreamLimit {
            model, upstream, ..
        } => Some((model, upstream)),
        other => panic!("held by {other:?}"),
    }
}

#[test]
fn a_launch_is_held_by_the_limit_of_its_model_alone() {
    let limits = standing(&[keyed("a1", "glm-5.3")]);
    let glm = through_gateway(Some("glm-5.3"), Some("a1"));
    assert_eq!(
        held(&glm, &limits),
        Some((Some("glm-5.3".into()), Some("https://gateway".into())))
    );
    let gpt = through_gateway(Some("gpt-5.5"), Some("a1"));
    assert_eq!(held(&gpt, &limits), None);
}

#[test]
fn a_launch_models_alias_names_the_model_its_requests_name() {
    assert!(names_model("glm-5.3", "glm-5.3"));
    assert!(names_model("opus", "claude-opus-4-5-20251101"));
    assert!(names_model("opus[1m]", "claude-opus-4-5-20251101"));
    assert!(names_model("claude-opus-4-5", "claude-opus-4-5-20251101"));
    assert!(!names_model("sonnet", "claude-opus-4-5-20251101"));
    assert!(!names_model("op", "claude-opus-4-5"));
    assert!(!names_model("gpt-5.5", "gpt-5"));
    assert!(names_model("haiku", "claude-3-5-haiku-20241022"));
    assert!(!names_model("gpt-5.5", "gpt-5.5-mini"));
    assert!(!names_model("gpt-5.1-codex", "gpt-5.1-codex-mini"));
    let limits = standing(&[keyed("a1", "claude-opus-4-5-20251101")]);
    assert!(held(&through_gateway(Some("opus"), Some("a1")), &limits).is_some());
}

#[test]
fn a_launch_is_held_by_its_own_accounts_limit_or_any_before_one_is_known() {
    let limits = standing(&[keyed("a2", "glm-5.3")]);
    assert_eq!(
        held(&through_gateway(Some("glm-5.3"), Some("a1")), &limits),
        None
    );
    assert!(held(&through_gateway(Some("glm-5.3"), None), &limits).is_some());
}

#[test]
fn an_agent_of_no_known_model_is_not_held() {
    let limits = standing(&[keyed("a1", "glm-5.3")]);
    assert_eq!(held(&through_gateway(None, Some("a1")), &limits), None);
}

#[test]
fn a_restore_whose_last_limit_named_a_model_is_held_by_that_key_alone() {
    let limits = standing(&[keyed("a1", "opus"), keyed("a1", "haiku")]);
    let restore = Sends {
        last: Some(keyed("a1", "haiku")),
        ..through_gateway(Some("opus"), Some("a1"))
    };
    assert_eq!(
        held(&restore, &limits).map(|(model, _)| model),
        Some(Some("haiku".into()))
    );
    let lifted = standing(&[keyed("a1", "opus")]);
    assert_eq!(held(&restore, &lifted), None);
    // A last limit of no model leaves the restore to its launch model.
    let unnamed = Sends {
        last: Some(Key {
            model: None,
            ..keyed("a1", "haiku")
        }),
        ..restore
    };
    assert!(held(&unnamed, &lifted).is_some());
}

#[test]
fn an_agents_own_login_is_held_by_its_tools_limits_of_its_model() {
    let limits = standing(&[own("claude", "opus"), own("codex", "gpt-5.5")]);
    let claude = |model: &str| Sends {
        route: ProxyRoute::OwnLogin,
        ..through_gateway(Some(model), None)
    };
    assert_eq!(
        held(&claude("opus"), &limits),
        Some((Some("opus".into()), None))
    );
    assert_eq!(held(&claude("gpt-5.5"), &limits), None);
    // A launch that bypasses the proxy meets none of the limits.
    let direct = Sends {
        route: ProxyRoute::Direct,
        ..claude("opus")
    };
    assert_eq!(held(&direct, &limits), None);
}
