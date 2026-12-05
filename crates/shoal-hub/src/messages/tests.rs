use super::{Messages, write_message};
use crate::test_support::linked;

#[tokio::test]
async fn messages_read_back_whole_however_their_bytes_arrive() {
    let link = linked();
    let (incoming, mut out) = link.stream();
    write_message(&mut out, &"first").await.unwrap();
    let encoded = shoal_protocol::encoding::encode(&vec![1u64, 2]).unwrap();
    let framed = [(encoded.len() as u32).to_be_bytes().as_slice(), &encoded].concat();
    let (head, tail) = framed.split_at(3);
    out.write(head).await.unwrap();
    out.write(tail).await.unwrap();
    // Its end waits until the reader dropped the stream.
    tokio::spawn(out.end(None));
    let mut messages = Messages::new(incoming);
    assert_eq!(messages.next::<String>().await.unwrap().unwrap(), "first");
    assert_eq!(messages.next::<Vec<u64>>().await.unwrap().unwrap(), [1, 2]);
    assert!(messages.next::<String>().await.unwrap().is_none());
}

#[tokio::test]
async fn a_stream_that_ends_inside_a_message_fails() {
    let link = linked();
    let (incoming, mut out) = link.stream();
    out.write(&[0, 0, 0, 9, 1]).await.unwrap();
    tokio::spawn(out.end(None));
    let error = Messages::new(incoming).next::<String>().await.unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("inside a message"), "{error}");
}
