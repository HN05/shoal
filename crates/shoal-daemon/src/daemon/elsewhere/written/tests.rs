use shoal_protocol::protocol::AlertTarget;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::threads::{NewPost, ThreadNumber, ThreadOpening};

use super::*;

fn written(mut operation: Operation) -> Option<(String, WrittenIn)> {
    let written = written_text(&mut operation)?;
    Some((written.text.clone(), written.written_in.clone()))
}

#[test]
fn each_request_that_writes_a_text_gives_it_with_where_it_was_written() {
    let here = WrittenIn::Here(Some("/work/three".into()));
    let opening = ThreadOpening {
        body: Some("See [[pr42]]".into()),
        ..ThreadOpening::named("Which base?")
    };
    let opened = Operation::Thread(ThreadMethod::OpenThread {
        opening,
        kind: None,
        to: None,
        from: None,
        written_in: here.clone(),
    });
    let posted = Operation::Thread(ThreadMethod::Post {
        thread: ThreadNumber::Own(2),
        post: Box::new(NewPost {
            text: "Ask [[s.]]".into(),
            ..NewPost::default()
        }),
        attachments: Vec::new(),
        code: Vec::new(),
        edits: Vec::new(),
        expected: None,
        from: None,
        written_in: WrittenIn::HERE,
    });
    let sent = Operation::Alert(AlertMethod::SendAlert {
        to: AlertTarget::Up,
        from: None,
        written_in: here.clone(),
        message: "Rebase onto [[pr42]]".into(),
        attachments: Vec::new(),
        wake: false,
    });
    assert_eq!(written(opened), Some(("See [[pr42]]".into(), here.clone())));
    let own = WrittenIn::HERE;
    assert_eq!(written(posted), Some(("Ask [[s.]]".into(), own)));
    assert_eq!(written(sent), Some(("Rebase onto [[pr42]]".into(), here)));
}

#[test]
fn a_forward_without_a_note_writes_no_text() {
    let forwarded = Operation::Thread(ThreadMethod::ForwardThread {
        thread: ThreadNumber::Own(2),
        to: None,
        note: None,
        unlink: false,
        from: None,
        written_in: WrittenIn::HERE,
    });
    assert_eq!(written(forwarded), None);
}

#[test]
fn a_text_names_the_space_its_writer_acts_as() {
    let from = SpaceSelector::Number(3.into());
    let mut sent = Operation::Alert(AlertMethod::SendAlert {
        to: AlertTarget::Up,
        from: Some(from.clone()),
        written_in: WrittenIn::HERE,
        message: "Rebase onto [[pr42]]".into(),
        attachments: Vec::new(),
        wake: false,
    });
    let written = written_text(&mut sent).unwrap();
    assert_eq!(written.from, Some(&from));
}
