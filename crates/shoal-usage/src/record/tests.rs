use super::*;

pub(crate) fn samples() -> Vec<Usage> {
    let mut samples = given();
    let unsigned = Usage {
        account: None,
        ..samples[0].clone()
    };
    samples.push(unsigned);
    samples
}

fn given() -> Vec<Usage> {
    vec![
        Usage {
            machine: Some(MemberId::from("m-desk".to_owned())),
            execution: ExecutionId::from("6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f".to_owned()),
            session: AgentSessionId::from("0b7f2c4e-1d3a-4c5b-9e8f-7a6b5c4d3e2f".to_owned()),
            agent: Agent::Main,
            turn: Some(3),
            response: Some("msg_011CgidnWSWEhnLYBNNMimg5".to_owned()),
            tool: Tool {
                name: "claude".to_owned(),
                version: Some("2.3.1".to_owned()),
            },
            model: Some("claude-opus-5-5".to_owned()),
            service_tier: Some("standard".to_owned()),
            mode: "worker".to_owned(),
            origin: Some("https://git.example.com/team/app.git".to_owned()),
            account: Some(Account {
                hash: AccountHash::of("dev@example.com"),
                login: Login::Subscription,
            }),
            tokens: Tokens {
                uncached: 2,
                cache_read: 41_164,
                cache_write_5m: 967,
                cache_write_1h: 3_300,
                output: 292,
                reasoning: 74,
            },
        },
        Usage {
            machine: None,
            execution: ExecutionId::from("9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d".to_owned()),
            session: AgentSessionId::from("019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b".to_owned()),
            agent: Agent::Subagent {
                id: Some("a4231b5d34d3f9ed7".to_owned()),
            },
            turn: None,
            response: None,
            tool: Tool {
                name: "codex".to_owned(),
                version: None,
            },
            model: None,
            service_tier: None,
            mode: "chat".to_owned(),
            origin: None,
            account: Some(Account {
                hash: AccountHash::of("sk-proxy"),
                login: Login::Gateway,
            }),
            tokens: Tokens {
                uncached: 1_200,
                cache_read: 0,
                cache_write_5m: 0,
                cache_write_1h: 0,
                output: 80,
                reasoning: 0,
            },
        },
        Usage {
            machine: None,
            execution: ExecutionId::from("9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d".to_owned()),
            session: AgentSessionId::from("019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b".to_owned()),
            agent: Agent::Subagent { id: None },
            turn: Some(1),
            response: Some("resp_0a1b2c3d".to_owned()),
            tool: Tool {
                name: "codex".to_owned(),
                version: Some("0.130.0".to_owned()),
            },
            model: Some("gpt-5.5-codex".to_owned()),
            service_tier: Some("priority".to_owned()),
            mode: "review".to_owned(),
            origin: None,
            account: Some(Account {
                hash: AccountHash::of("key"),
                login: Login::ApiKey,
            }),
            tokens: Tokens::default(),
        },
    ]
}

#[test]
fn an_account_hash_never_holds_the_account() {
    let hash = AccountHash::of("dev@example.com");
    let text = serde_json::to_string(&hash).unwrap_or_default();
    assert!(!text.contains("example"), "{text}");
    assert_eq!(hash, AccountHash::of("dev@example.com"));
    assert_ne!(hash, AccountHash::of("ops@example.com"));
}
