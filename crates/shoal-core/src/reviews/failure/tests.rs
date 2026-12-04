use proptest::{collection::vec, prelude::*};
use serde_json::json;
use shoal_protocol::reviews::FailureReason;

use super::*;
use crate::test_support::properties::config;

#[test]
fn known_phrases_name_their_failure() {
    for (text, reason) in [
        (
            "You've hit your usage limit. Upgrade to Pro",
            FailureReason::UsageLimit,
        ),
        (
            "You’ve reached your Claude limit",
            FailureReason::UsageLimit,
        ),
        (
            "Weekly limit reached · resets 5pm",
            FailureReason::UsageLimit,
        ),
        (
            "Session limits has been exceeded",
            FailureReason::UsageLimit,
        ),
        ("error: usage_limit_reached", FailureReason::UsageLimit),
        (
            "insufficient_quota: check your plan",
            FailureReason::QuotaExhausted,
        ),
        (
            "You exceeded your current quota",
            FailureReason::QuotaExhausted,
        ),
        ("Credit balance is too low", FailureReason::QuotaExhausted),
        ("rate_limit_error", FailureReason::RateLimit),
        ("Too Many Requests", FailureReason::RateLimit),
        ("HTTP error: 429", FailureReason::RateLimit),
        ("status code=429", FailureReason::RateLimit),
        ("request failed (429)", FailureReason::RateLimit),
        (
            "authentication_error: invalid x-api-key",
            FailureReason::AuthenticationFailed,
        ),
        (
            "Please sign in with `claude auth login`",
            FailureReason::AuthenticationFailed,
        ),
    ] {
        assert_eq!(classify_text(text), Some(reason), "{text}");
    }
    for text in [
        "port 4290",
        "status 4291",
        "the reviewer finished",
        "limit the cache",
    ] {
        assert_eq!(classify_text(text), None, "{text}");
    }
}

#[test]
fn envelopes_are_read_from_their_error_fields_only() {
    assert_eq!(
        classify_envelope(&json!({"error": {"type": "rate_limit_error"}})),
        Some(FailureReason::RateLimit)
    );
    assert_eq!(
        classify_envelope(&json!({"is_error": true, "result": "You've hit your limit"})),
        Some(FailureReason::UsageLimit)
    );
    assert_eq!(
        classify_envelope(&json!({"api_error_status": 429, "result": "{}"})),
        Some(FailureReason::RateLimit)
    );
    // A review that discusses rate limits is a review.
    let review = json!({"summary": "Handle the rate limit", "findings": []});
    assert_eq!(
        classify_envelope(&json!({"result": review.to_string(), "structured_output": null})),
        None
    );
    assert_eq!(classify_envelope(&review), None);
}

#[test]
fn diagnostics_count_error_lines_and_events_only() {
    let stderr = "\x1b[31mERROR\x1b[0m: Too many requests\n";
    assert_eq!(classify_diagnostic(stderr), Some(FailureReason::RateLimit));
    let event = r#"{"type":"turn.failed","message":"You've hit your usage limit"}"#;
    assert_eq!(classify_diagnostic(event), Some(FailureReason::UsageLimit));
    let stamped = "2026-10-31T10:00:00Z error: insufficient_quota";
    assert_eq!(
        classify_diagnostic(stamped),
        Some(FailureReason::QuotaExhausted)
    );
    let echoed = "Reviewing the rate limit handling in src/api.rs";
    assert_eq!(classify_diagnostic(echoed), None);
}

#[test]
fn diagnostics_read_lines_wrapped_in_escapes() {
    let cleared = "\x1b[2K\x1b[1GError: Too many requests\x1b[?25h";
    assert_eq!(classify_diagnostic(cleared), Some(FailureReason::RateLimit));
    let event = r#"{"type":"error","message":"insufficient_quota"}"#;
    let titled = format!("\x1b]0;codex\x07{event}\x1b]8;;\x1b\\");
    assert_eq!(
        classify_diagnostic(&titled),
        Some(FailureReason::QuotaExhausted)
    );
}

#[test]
fn strip_escapes_removes_csi_sequences() {
    for (line, plain) in [
        ("\x1b[1;31mred\x1b[0m", "red"),
        ("\x1b[2K\x1b[1Gline", "line"),
        ("\x1b[?25lhidden\x1b[?25h", "hidden"),
        ("\x1b[2 qcursor", "cursor"),
    ] {
        assert_eq!(strip_escapes(line), plain, "{line:?}");
    }
}

#[test]
fn strip_escapes_removes_osc_sequences() {
    for (line, plain) in [
        ("\x1b]8;;https://example.com\x07link\x1b]8;;\x07", "link"),
        ("\x1b]0;title\x1b\\text", "text"),
    ] {
        assert_eq!(strip_escapes(line), plain, "{line:?}");
    }
}

#[test]
fn strip_escapes_keeps_unfinished_and_unknown_sequences() {
    for line in [
        "text\x1b[31",
        "text\x1b[",
        "text\x1b",
        "text\x1b]0;title",
        "\x1b]0;title\x1b[31m",
        "\x1bctext",
        "\x1b[31\u{e9}text",
    ] {
        let expected = line.replace("\x1b[31m", "");
        assert_eq!(strip_escapes(line), expected, "{line:?}");
    }
}

fn plain_text() -> impl Strategy<Value = String> {
    vec(any::<char>().prop_filter("no ESC", |c| *c != '\x1b'), 0..24)
        .prop_map(|chars| chars.into_iter().collect())
}

fn csi() -> impl Strategy<Value = String> {
    (
        vec(0x30u8..=0x3f, 0..4),
        vec(0x20u8..=0x2f, 0..2),
        0x40u8..=0x7e,
    )
        .prop_map(|(parameters, intermediates, last)| {
            let body: Vec<u8> = [parameters, intermediates, vec![last]].concat();
            format!("\x1b[{}", String::from_utf8(body).unwrap())
        })
}

fn osc() -> impl Strategy<Value = String> {
    let body = vec(
        any::<char>().prop_filter("no terminator", |c| !matches!(c, '\x07' | '\x1b')),
        0..12,
    );
    (body, any::<bool>()).prop_map(|(body, bell)| {
        let terminator = if bell { "\x07" } else { "\x1b\\" };
        format!("\x1b]{}{terminator}", body.into_iter().collect::<String>())
    })
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn strip_escapes_keeps_a_line_without_escapes(line in plain_text()) {
        prop_assert_eq!(strip_escapes(&line), line);
    }

    /// Sequences between the pieces of a line leave the line itself.
    #[test]
    fn strip_escapes_leaves_the_line_between_sequences(
        pieces in vec((plain_text(), prop_oneof![csi(), osc()]), 0..6),
        last in plain_text(),
    ) {
        let wrapped: String = pieces
            .iter()
            .flat_map(|(text, sequence)| [text.as_str(), sequence.as_str()])
            .chain([last.as_str()])
            .collect();
        let line: String = pieces
            .iter()
            .map(|(text, _)| text.as_str())
            .chain([last.as_str()])
            .collect();
        prop_assert_eq!(strip_escapes(&wrapped), line);
    }
}
