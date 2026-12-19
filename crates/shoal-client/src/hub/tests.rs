use anyhow::Result;
use shoal_protocol::paths::Paths;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixListener;

use super::{answered_by_this_release, relay};

#[test]
fn a_daemon_of_this_release_answers_where_to_update() {
    let answered = answered_by_this_release(Ok(7)).unwrap();
    assert_eq!(answered, Some(7));
}

#[test]
fn no_daemon_of_this_release_leaves_the_update_to_this_machine() {
    let mismatch = shoal_protocol::connection::ProtocolMismatch {
        daemon: 1,
        updating: false,
        refusal: None,
    };
    let stranded = anyhow::Error::new(mismatch).context("the daemon did not restart");
    assert_eq!(answered_by_this_release::<u8>(Err(stranded)).unwrap(), None);
    let absent = std::io::Error::from(std::io::ErrorKind::NotFound);
    let absent = anyhow::Error::new(absent).context("connect to the socket");
    assert_eq!(answered_by_this_release::<u8>(Err(absent)).unwrap(), None);
}

#[test]
fn a_daemon_that_refuses_the_update_fails_it() {
    let refused = answered_by_this_release::<u8>(Err(anyhow::anyhow!("denied")));
    assert!(refused.is_err());
}

#[tokio::test]
async fn a_relay_carries_what_the_daemon_sent_before_closing_while_input_still_comes() -> Result<()>
{
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let (mut input, relayed_input) = tokio::io::duplex(64);
    // Room for one byte keeps the reply in the relay until the test reads
    // it, after the relay has failed to write the input to the daemon.
    let (relayed_output, mut output) = tokio::io::duplex(1);
    let relaying = tokio::spawn(async move { relay(&paths, relayed_input, relayed_output).await });
    let (mut daemon, _) = listener.accept().await?;
    daemon.write_all(b"{\"reply\":\"left\"}\n").await?;
    drop(daemon);
    while input.write_all(b"{\"report\":{}}\n").await.is_ok() {}
    let mut carried = String::new();
    output.read_to_string(&mut carried).await?;
    assert_eq!(carried, "{\"reply\":\"left\"}\n");
    relaying.await?
}
