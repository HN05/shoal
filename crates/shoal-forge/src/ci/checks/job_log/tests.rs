use super::*;

fn served(body: &str, omitted: u64) -> JobLog {
    let text = Text {
        body: body.into(),
        omitted,
    };
    JobLog::served(&text, str::to_uppercase)
}

#[test]
fn a_whole_log_keeps_every_line() {
    assert_eq!(
        served("first\nlast\n", 0),
        JobLog {
            text: "FIRST\nLAST\n".into(),
            start_left_out: false,
        }
    );
}

#[test]
fn a_log_without_its_start_drops_the_line_cut_short() {
    assert_eq!(
        served("rst\nsecond\nlast\n", 2),
        JobLog {
            text: "SECOND\nLAST\n".into(),
            start_left_out: true,
        }
    );
}

#[test]
fn a_log_without_its_start_or_a_whole_line_is_empty() {
    assert_eq!(served("cut", 7).text, "");
}
