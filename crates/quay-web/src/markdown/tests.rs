use super::*;

#[test]
fn html_in_the_text_shows_as_text() {
    let html = to_html("Run <script>alert(1)</script> and <img src=x onerror=alert(1)>");

    assert!(!html.contains("<script"), "{html}");
    assert!(!html.contains("<img"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
}

#[test]
fn a_web_link_opens_in_another_tab() {
    let html = to_html("See [the docs](https://example.com/a?b=1&c=2).");

    assert!(
        html.contains(r#"<a href="https://example.com/a?b=1&amp;c=2" target="_blank" rel="noopener noreferrer">the docs</a>"#),
        "{html}"
    );
}

#[test]
fn a_link_that_would_run_script_keeps_only_its_text() {
    let html = to_html("[click](javascript:alert(1)) and [data](data:text/html,x)");

    assert!(!html.contains("href"), "{html}");
    assert!(html.contains("click"), "{html}");
}

#[test]
fn an_image_becomes_a_link_and_loads_nothing() {
    let html = to_html("![chart](https://example.com/chart.png)");

    assert!(!html.contains("<img"), "{html}");
    assert!(
        html.contains(r#"href="https://example.com/chart.png""#),
        "{html}"
    );
    assert!(html.contains("chart</a>"), "{html}");
}

#[test]
fn tables_render() {
    let html = to_html("| Check | Result |\n|---|---|\n| Tests | 14 passed |");

    assert!(html.contains("<table>"), "{html}");
    assert!(html.contains("<td>14 passed</td>"), "{html}");
}
