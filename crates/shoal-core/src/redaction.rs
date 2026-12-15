pub(crate) const REDACTED: &str = "[redacted]";

pub(crate) fn credential_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "auth",
        "token",
        "secret",
        "signature",
        "key",
        "pass",
        "cookie",
        "session",
        "credential",
    ]
    .iter()
    .any(|part| name.contains(part))
}
