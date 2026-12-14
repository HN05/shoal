use agent_sessions::TokenUsage;

use super::*;
use crate::record::Agent;
use shoal_protocol::usage::{AccountHash, Login};

fn source() -> Source {
    Source {
        machine: Some(MemberId::from("m-desk")),
        execution: ExecutionId::from("e1"),
        session: AgentSessionId::from("s1"),
        tool: Tool {
            name: "claude".to_owned(),
            version: None,
        },
        mode: "worker".to_owned(),
        origin: Some("https://git.example.com/team/app.git".to_owned()),
        account: Some(Account {
            hash: AccountHash::of("dev@example.com"),
            login: Login::Subscription,
        }),
    }
}

fn response(at: Option<UnixTime>) -> Response {
    Response {
        at,
        agent: Agent::Subagent {
            id: Some("a1".to_owned()),
        },
        turn: Some(2),
        usage: TokenUsage {
            response: Some("msg_1".to_owned()),
            tool_version: Some("2.3.1".to_owned()),
            model: Some("claude-opus-5-5".to_owned()),
            service_tier: Some("priority".to_owned()),
            input: 30,
            cache_read: 10,
            output: 5,
            ..TokenUsage::default()
        },
    }
}

#[test]
fn a_record_takes_its_response_and_the_sessions_source() {
    let at = UnixTime::from_seconds(100);
    let made = source().record(response(Some(at)), UnixTime::from_seconds(900));
    let expected = Usage {
        machine: Some(MemberId::from("m-desk")),
        execution: ExecutionId::from("e1"),
        session: AgentSessionId::from("s1"),
        agent: Agent::Subagent {
            id: Some("a1".to_owned()),
        },
        turn: Some(2),
        response: Some("msg_1".to_owned()),
        tool: Tool {
            name: source().tool.name,
            version: Some("2.3.1".to_owned()),
        },
        model: Some("claude-opus-5-5".to_owned()),
        service_tier: Some("priority".to_owned()),
        mode: "worker".to_owned(),
        origin: source().origin,
        account: source().account,
        tokens: Tokens {
            uncached: 20,
            cache_read: 10,
            output: 5,
            ..Tokens::default()
        },
    };
    assert_eq!(
        made,
        Made {
            at,
            usage: expected
        }
    );
}

#[test]
fn a_record_whose_report_states_no_time_takes_the_time_it_was_read() {
    let read_at = UnixTime::from_seconds(900);
    assert_eq!(source().record(response(None), read_at).at, read_at);
}
