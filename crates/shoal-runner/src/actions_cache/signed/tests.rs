use hyper::header::HeaderValue;

use super::*;

const SECRET: &[u8] = b"secret";

/// The headers forgejo-runner's proxy sends, signed with `secret` as its
/// `ComputeMac` signs them.
fn signed(secret: &[u8], timestamp: &str, isolation: &str) -> HeaderMap {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    mac.update(format!("owner/repo>41>{timestamp}>{isolation}").as_bytes());
    let mut headers = HeaderMap::new();
    let mut set = |name: &'static str, value: &str| {
        headers.insert(name, HeaderValue::from_str(value).unwrap());
    };
    set("forgejo-cache-repo", "owner/repo");
    set("forgejo-cache-runnumber", "41");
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

#[test]
fn a_request_the_proxy_signed_names_its_job() {
    let signer = signer(&signed(SECRET, "999", ""), SECRET, NOW).unwrap();
    assert_eq!(
        signer,
        Signer {
            repository: "owner/repo".into(),
            run: "41".into(),
            proxy: "http://127.0.0.1:4000".into(),
            proxy_run: "abc".into(),
        }
    );
}

#[test]
fn the_isolation_key_is_part_of_the_signature() {
    let headers = signed(SECRET, "999", "refs/pull/3/head");
    assert!(signer(&headers, SECRET, NOW).is_some());
    let mut forged = headers;
    forged.remove("forgejo-cache-writeisolationkey");
    assert_eq!(signer(&forged, SECRET, NOW), None);
}

#[test]
fn another_secret_or_a_later_timestamp_is_refused() {
    assert_eq!(signer(&signed(b"other", "999", ""), SECRET, NOW), None);
    assert_eq!(signer(&signed(SECRET, "1001", ""), SECRET, NOW), None);
}

#[test]
fn a_changed_run_is_refused() {
    let mut headers = signed(SECRET, "999", "");
    headers.insert("forgejo-cache-runnumber", HeaderValue::from_static("42"));
    assert_eq!(signer(&headers, SECRET, NOW), None);
}
