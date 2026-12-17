use hyper::header::HeaderValue;

use super::*;

const SECRET: &[u8] = b"secret";

/// The headers forgejo-runner's proxy sends for run 41 of `owner/repo`,
/// signed with `secret` as its `ComputeMac` signs them.
fn signed_headers(secret: &[u8], timestamp: &str, isolation: &str) -> HeaderMap {
    headers_of("owner/repo", "41", secret, timestamp, isolation)
}

/// The headers the proxy of run `run` of `repository` sends.
pub(in crate::actions_cache) fn headers_of(
    repository: &str,
    run: &str,
    secret: &[u8],
    timestamp: &str,
    isolation: &str,
) -> HeaderMap {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    mac.update(format!("{repository}>{run}>{timestamp}>{isolation}").as_bytes());
    let mut headers = HeaderMap::new();
    let mut set = |name: &'static str, value: &str| {
        headers.insert(name, HeaderValue::from_str(value).unwrap());
    };
    set("forgejo-cache-repo", repository);
    set("forgejo-cache-runnumber", run);
    set("forgejo-cache-timestamp", timestamp);
    set(
        "forgejo-cache-mac",
        &hex::encode(mac.finalize().into_bytes()),
    );
    set("forgejo-cache-host", "http://127.0.0.1:4000");
    set("forgejo-cache-runid", "abc");
    if !isolation.is_empty() {
        set("forgejo-cache-writeisolationkey", isolation);
    }
    headers
}

const NOW: UnixTime = UnixTime::from_seconds(1_000);

/// The signer of `headers`, when `SECRET` signed them.
fn signer(headers: &HeaderMap) -> Option<Signer> {
    signed(headers, NOW)
        .filter(|signed| signed.is_signed_with(SECRET))
        .map(|signed| signed.signer)
}

#[test]
fn a_request_the_proxy_signed_names_its_job() {
    assert_eq!(
        signer(&signed_headers(SECRET, "999", "")),
        Some(Signer {
            repository: "owner/repo".into(),
            run: "41".into(),
            proxy: "http://127.0.0.1:4000".into(),
            proxy_run: "abc".into(),
        })
    );
}

#[test]
fn the_isolation_key_is_part_of_the_signature() {
    let headers = signed_headers(SECRET, "999", "refs/pull/3/head");
    assert!(signer(&headers).is_some());
    let mut forged = headers;
    forged.remove("forgejo-cache-writeisolationkey");
    assert_eq!(signer(&forged), None);
}

#[test]
fn another_secret_or_a_later_timestamp_is_refused() {
    assert_eq!(signer(&signed_headers(b"other", "999", "")), None);
    assert_eq!(signer(&signed_headers(SECRET, "1001", "")), None);
}

#[test]
fn a_changed_run_is_refused() {
    let mut headers = signed_headers(SECRET, "999", "");
    headers.insert("forgejo-cache-runnumber", HeaderValue::from_static("42"));
    assert_eq!(signer(&headers), None);
}
