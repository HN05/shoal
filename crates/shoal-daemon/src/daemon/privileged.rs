//! What the daemon learns of the machine's privileged service, whose absence
//! or failure leaves every other operation as it is.
use std::sync::Arc;

use shoal_core::host_readings::HostReadings;
use shoal_privileged_protocol::{Client, Status, Unavailable};

use super::{Manager, log};

/// The service of this machine. A development build leaves it to the
/// installed Shoal.
fn installed(host: &HostReadings) -> Option<Client> {
    let ours = shoal_core::build::changes_user_files();
    host.read(|| ours.then(Client::installed), None)
}

/// Log what the service offers as the daemon starts. Each later use of it
/// learns its state anew, since the service stops while nobody needs it.
pub(super) async fn report(manager: Arc<Manager>) {
    let Some(client) = installed(&manager.host) else {
        return;
    };
    let probe = manager
        .slow_record
        .pass("privileged service", status(client));
    if let Some(line) = finding(&probe.await) {
        log!("{line}");
    }
}

/// The service's answer, awaited apart from the runtime's threads, which its
/// client would block.
async fn status(client: Client) -> Result<Status, Unavailable> {
    let asked = tokio::task::spawn_blocking(move || client.status()).await;
    asked.unwrap_or_else(|error| Err(Unavailable::Lost(error.to_string())))
}

/// The log's line, or `None` on a machine without the service.
fn finding(status: &Result<Status, Unavailable>) -> Option<String> {
    let operations = match status {
        Ok(status) => &status.operations,
        Err(Unavailable::Absent) => return None,
        Err(unavailable) => return Some(format!("{unavailable}; going on without it")),
    };
    let named = operations.iter().map(|operation| {
        let name = &operation.name;
        match &operation.unavailable {
            Some(why) => format!("{name} (unavailable: {why})"),
            None => name.clone(),
        }
    });
    let named: Vec<_> = named.collect();
    Some(match named.is_empty() {
        true => "the privileged service offers no operation".to_owned(),
        false => format!("the privileged service offers {}", named.join(", ")),
    })
}

#[cfg(test)]
mod tests;
