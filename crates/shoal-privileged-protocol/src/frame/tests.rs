use std::thread;

use super::*;

#[test]
fn a_message_arrives_as_it_was_sent() {
    let mut sent = Vec::new();
    write_frame(&mut sent, b"{}").unwrap();

    assert_eq!(sent, [0, 0, 0, 2, b'{', b'}']);
    assert_eq!(read_frame(&mut sent.as_slice()).unwrap(), b"{}");
}

#[test]
fn a_length_past_the_limit_is_refused_before_its_message() {
    let claimed = u32::MAX.to_be_bytes();
    let error = read_frame(&mut claimed.as_slice()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);

    let long = vec![b' '; MAX_FRAME + 1];
    assert!(write_frame(&mut Vec::new(), &long).is_err());
}

#[test]
fn a_truncated_message_is_an_error() {
    let truncated = [0, 0, 0, 9, b'{'];
    let error = read_frame(&mut truncated.as_slice()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn a_peer_that_keeps_sending_slowly_cannot_outlast_the_deadline() {
    let (reader, mut writer) = UnixStream::pair().unwrap();
    let sending = thread::spawn(move || {
        while writer.write_all(&[0]).is_ok() {
            thread::sleep(Duration::from_millis(5));
        }
    });
    let mut everything = Vec::new();

    let read = Timed::new(&reader, Duration::from_millis(60)).read_to_end(&mut everything);

    assert!(read.is_err());
    drop(reader);
    sending.join().unwrap();
}
