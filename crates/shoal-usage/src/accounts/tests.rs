use shoal_protocol::usage::Login;

use super::*;

pub(super) fn samples() -> Vec<ExecutionAccount> {
    [
        ("e1", Login::Subscription, "dev@example.com"),
        ("e2", Login::ApiKey, "key"),
        ("e3", Login::Gateway, "sk-proxy"),
    ]
    .map(|(id, login, identity)| ExecutionAccount {
        space: SpaceId::from("space-0"),
        execution: ExecutionId::from(id),
        account: Account::new(login, identity).unwrap(),
    })
    .to_vec()
}
