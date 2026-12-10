use tokio::{io::BufReader, net::UnixStream};

use super::*;
use crate::protocol;

#[tokio::test]
async fn cancel_reaches_a_connected_execution_only() {
    let cancels = TurnCancels::default();
    let execution = ExecutionId::from("e1");
    assert!(!cancels.cancel(&execution), "nothing is connected yet");
    let (daemon, wrapper) = UnixStream::pair().unwrap();
    let (_, writer) = daemon.into_split();
    let controls = Controls::new(writer);
    let (ending, ended) = watch::channel(false);
    let mut wrapper = BufReader::new(wrapper);
    let wrapper_reads = async {
        tokio::task::yield_now().await;
        assert!(cancels.cancel(&execution), "the execution is connected");
        let control = protocol::read::<Control>(&mut wrapper).await;
        ending.send_replace(true);
        control
    };
    let ((), control) = tokio::join!(cancels.forward(&execution, &controls, ended), wrapper_reads);
    assert!(matches!(control, Ok(Control::CancelTurn)), "{control:?}");
    assert!(!cancels.cancel(&execution), "the connection ended");
}
