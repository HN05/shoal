//! IOKit's system power notifications. macOS tells a client registered
//! this way only of full wakes, so a dark wake passes unseen.
use std::{ffi::c_void, time::Duration};

use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use objc2_io_kit::{
    IOAllowPowerChange, IONotificationPort, IORegisterForSystemPower, io_connect_t, io_service_t,
    kIOMessageCanSystemSleep as CAN_SYSTEM_SLEEP, kIOMessageSystemHasPoweredOn as HAS_POWERED_ON,
    kIOMessageSystemWillSleep as WILL_SLEEP,
};
use tokio::sync::mpsc;

use super::{PowerEvent, PowerEvents};
use shoal_daemon_base::log;

/// How long macOS waits for a will-sleep notification's acknowledgement.
const ALLOWANCE: Duration = Duration::from_secs(30);

/// What the callback reaches: the root power domain's port, which
/// acknowledges notifications, and where announcements go.
struct Context {
    port: io_connect_t,
    events: mpsc::UnboundedSender<PowerEvent<Acknowledgement>>,
}

/// A will-sleep notification's acknowledgement, which lets the sleep go
/// once dropped.
pub struct Acknowledgement {
    port: io_connect_t,
    notification: isize,
}

impl Drop for Acknowledgement {
    fn drop(&mut self) {
        IOAllowPowerChange(self.port, self.notification);
    }
}

pub struct IoKit {
    events: mpsc::UnboundedReceiver<PowerEvent<Acknowledgement>>,
}

/// IOKit's notifications, once their thread registered for them.
pub async fn connect() -> Option<IoKit> {
    let (sender, events) = mpsc::unbounded_channel();
    let (registered, answer) = tokio::sync::oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("sleep lock".into())
        .spawn(move || listen(sender, registered));
    if let Err(error) = spawned {
        log!("sleep lock: could not start its thread: {error}");
        return None;
    }
    match answer.await {
        Ok(Ok(())) => Some(IoKit { events }),
        Ok(Err(error)) => {
            log!("sleep lock: {error}");
            None
        }
        Err(_) => None,
    }
}

/// Register for the notifications and run their run loop for as long as
/// the daemon runs, saying on `registered` whether the registration took.
fn listen(
    events: mpsc::UnboundedSender<PowerEvent<Acknowledgement>>,
    registered: tokio::sync::oneshot::Sender<Result<(), &'static str>>,
) {
    // One pointer, which the callback and this thread both go through. It
    // lives as long as the run loop, which never returns.
    let context = Box::into_raw(Box::new(Context { port: 0, events }));
    let mut notify_port = std::ptr::null_mut();
    let mut notifier = 0;
    // SAFETY: the context outlives the registration, the callback takes the
    // arguments IOKit passes, and the out-pointers are valid for writes.
    let port = unsafe {
        IORegisterForSystemPower(
            context.cast(),
            &raw mut notify_port,
            Some(notified),
            &raw mut notifier,
        )
    };
    if port == 0 || notify_port.is_null() {
        let _ = registered.send(Err("IOKit refused the system power registration"));
        return;
    }
    // SAFETY: the context is never freed, and the callback reads it only
    // from the run loop, which runs once this write is done.
    unsafe { (*context).port = port };
    let _ = registered.send(Ok(()));
    // SAFETY: the port came from the registration and is never destroyed.
    let source = unsafe { IONotificationPort::run_loop_source(notify_port) };
    // SAFETY: Core Foundation defines the constant before any code runs.
    let mode = unsafe { kCFRunLoopDefaultMode };
    if let Some(run_loop) = CFRunLoop::current() {
        run_loop.add_source(source.as_deref(), mode);
        CFRunLoop::run();
    }
}

/// IOKit's callback: let an idle sleep go, hold a coming sleep for the
/// daemon, and pass on a full wake.
unsafe extern "C-unwind" fn notified(
    refcon: *mut c_void,
    _: io_service_t,
    message: u32,
    argument: *mut c_void,
) {
    // SAFETY: the registration passed the leaked context as `refcon`.
    let context = unsafe { &*refcon.cast::<Context>() };
    let acknowledgement = || Acknowledgement {
        port: context.port,
        notification: argument as isize,
    };
    let event = match message {
        CAN_SYSTEM_SLEEP => return drop(acknowledgement()),
        WILL_SLEEP => PowerEvent::Sleeping {
            hold: Some(acknowledgement()),
            allowance: ALLOWANCE,
        },
        HAS_POWERED_ON => PowerEvent::Woke,
        _ => return,
    };
    // Once the daemon stops listening, a hold dropped here lets the sleep go.
    let _ = context.events.send(event);
}

impl PowerEvents for IoKit {
    type Hold = Acknowledgement;

    async fn next(&mut self) -> Option<PowerEvent<Acknowledgement>> {
        self.events.recv().await
    }
}
