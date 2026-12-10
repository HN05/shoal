use std::io::BufRead as _;

use tokio::sync::mpsc;

/// Each line the user types while the command goes on showing output,
/// until the input ends, as with Ctrl-D.
pub fn typed_lines() -> mpsc::UnboundedReceiver<String> {
    let (lines, typed) = mpsc::unbounded_channel();
    // A thread of its own, since a read of the terminal blocks: it ends with
    // the input, or with the process.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else {
                return;
            };
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    typed
}
