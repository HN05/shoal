use super::*;

fn kept(expires_at: i64) -> Kept {
    Kept {
        gateway: "https://shoal.example.com".parse().unwrap(),
        device: "0190a5b1-7c1e-7000-8000-000000000001".parse().unwrap(),
        access: AccessToken::from("access".to_owned()),
        access_expires_at: UnixTime::from_seconds(expires_at),
        renewal: RenewalToken::from("renewal".to_owned()),
    }
}

#[test]
fn an_access_token_serves_requests_until_shortly_before_it_expires() {
    let expires_at = 10_000;
    let ahead = RENEW_AHEAD.as_secs() as i64;

    assert!(kept(expires_at).fresh(UnixTime::from_seconds(expires_at - ahead - 1)));
    assert!(!kept(expires_at).fresh(UnixTime::from_seconds(expires_at - ahead)));
}

#[test]
fn tokens_last_as_long_as_the_answer_says_from_when_it_came() {
    let answer = TokenAnswer {
        access_token: AccessToken::from("access".to_owned()),
        token_type: "Bearer".into(),
        expires_in: 900,
        refresh_token: RenewalToken::from("renewal".to_owned()),
        device: "0190a5b1-7c1e-7000-8000-000000000001".parse().unwrap(),
    };
    let gateway: WebUrl = "https://shoal.example.com".parse().unwrap();

    let kept = Kept::answered(gateway, answer, UnixTime::from_seconds(1_000));

    assert_eq!(kept.access_expires_at, UnixTime::from_seconds(1_900));
    assert_eq!(kept.renewal.expose(), "renewal");
}
