//! Daemon operations a method follows to their end, such as a push.
use shoal_client::{
    connection::Daemon,
    operations::{Followed, Following},
};
use shoal_protocol::{
    approvals::Undecided,
    protocol::{
        RemoteError,
        operations::{Ended, Failure, OperationRef, Outcome},
    },
};

/// The outcome of `operation` once it ends, or its failure as the error the
/// client reads. Cancelling the call stops following and leaves the
/// operation running.
pub(crate) async fn ended<T>(daemon: &impl Daemon, operation: OperationRef) -> anyhow::Result<T>
where
    T: TryFrom<Outcome, Error = anyhow::Error>,
{
    let mut following = Following::open(daemon, operation, 0).await?;
    loop {
        match following.next().await? {
            Followed::Event(_) => {}
            Followed::Ended(Ended::Succeeded(outcome)) => return T::try_from(*outcome),
            Followed::Ended(Ended::Failed(failure)) => return Err(failed(failure)),
        }
    }
}

fn failed(failure: Failure) -> anyhow::Error {
    match failure {
        Failure::Refused { code, message } => RemoteError { code, message }.into(),
        Failure::Approval { request } => Undecided(request).into(),
        failure => anyhow::anyhow!("{}", failure.message().unwrap_or("the operation failed")),
    }
}
