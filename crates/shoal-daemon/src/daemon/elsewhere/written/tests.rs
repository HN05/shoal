use shoal_protocol::protocol::AlertTarget;
use shoal_protocol::threads::{NewPost, ThreadNumber, ThreadOpening};

use super::*;

fn written(mut operation: Operation) -> Option<(String, Option<String>)> {
    let (text, directory) = written_text(&mut operation)?;
    Some((
        text.clone(),
        directory.map(|path| path.display().to_string()),
    ))
}

#[test]
fn each_request_that_writes_a_text_gives_it_with_its_directory() {
    let directory = Some("/work/three".into());
    let opening = ThreadOpening {
        body: Some("See [[pr42]]".into()),
        ..ThreadOpening::named("Which base?")
    };
    let opened = Operation::Thread(ThreadMethod::OpenThread {
        opening,
        kind: None,
        to: None,
        from: None,
        directory: directory.clone(),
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
        directory: None,
    });
    let sent = Operation::Alert(AlertMethod::SendAlert {
        to: AlertTarget::Up,
        from: None,
        directory: directory.clone(),
        message: "Rebase onto [[pr42]]".into(),
        attachments: Vec::new(),
    });
    let here = Some("/work/three".to_owned());
    assert_eq!(written(opened), Some(("See [[pr42]]".into(), here.clone())));
    assert_eq!(written(posted), Some(("Ask [[s.]]".into(), None)));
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
        directory: None,
    });
    assert_eq!(written(forwarded), None);
}
