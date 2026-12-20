//! Reading an image from the clipboard of this machine, through the tool
//! each platform offers.
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use shoal_subprocess::Run;
use tokio::process::Command;

use crate::env::Environment;

/// How long a clipboard tool may take to answer.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// The image types a paste attaches, by MIME type, with their extensions,
/// the most widely read first.
const IMAGE_TYPES: [(&str, &str); 4] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
];

/// An image the clipboard holds.
pub(super) struct Image {
    pub(super) bytes: Vec<u8>,
    pub(super) extension: &'static str,
}

/// This machine's clipboard, as one tool reads it.
pub(super) trait ImageClipboard {
    /// The image the clipboard holds; none when it holds no image or the
    /// tool fails, as when it is not installed.
    fn image(&self) -> LocalBoxFuture<'_, Option<Image>>;
}

/// The clipboard of this machine's desktop session; none outside one.
pub(super) fn of_this_machine(env: &Environment) -> Option<Box<dyn ImageClipboard>> {
    if cfg!(target_os = "macos") {
        return Some(Box::new(Osascript));
    }
    if env.var("WAYLAND_DISPLAY").is_some() {
        return Some(Box::new(WlPaste));
    }
    env.var("DISPLAY")
        .is_some()
        .then(|| Box::new(Xclip) as Box<dyn ImageClipboard>)
}

/// macOS's clipboard, which AppleScript reads as PNG data.
struct Osascript;

/// The clipboard of a Wayland session.
struct WlPaste;

/// The clipboard of an X11 session.
struct Xclip;

impl ImageClipboard for Osascript {
    fn image(&self) -> LocalBoxFuture<'_, Option<Image>> {
        Box::pin(async {
            let script = "the clipboard as «class PNGf»";
            let output = read("osascript", &["-e", script]).await?;
            let bytes = applescript_data(&String::from_utf8(output).ok()?)?;
            Some(Image {
                bytes,
                extension: "png",
            })
        })
    }
}

impl ImageClipboard for WlPaste {
    fn image(&self) -> LocalBoxFuture<'_, Option<Image>> {
        Box::pin(async {
            let types = read("wl-paste", &["--list-types"]).await?;
            let (mime, extension) = offered_image(&String::from_utf8(types).ok()?)?;
            let bytes = read("wl-paste", &["--no-newline", "--type", mime]).await?;
            Some(Image { bytes, extension })
        })
    }
}

impl ImageClipboard for Xclip {
    fn image(&self) -> LocalBoxFuture<'_, Option<Image>> {
        Box::pin(async {
            let clipboard = ["-selection", "clipboard", "-out", "-target"];
            let targets = read("xclip", &[&clipboard[..], &["TARGETS"]].concat()).await?;
            let (mime, extension) = offered_image(&String::from_utf8(targets).ok()?)?;
            let bytes = read("xclip", &[&clipboard[..], &[mime]].concat()).await?;
            Some(Image { bytes, extension })
        })
    }
}

/// What `program` prints with `arguments`, once it succeeds.
async fn read(program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new(program);
    command.args(arguments);
    let run = Run::new(command).timeout(READ_TIMEOUT);
    Some(run.checked().await.ok()?.stdout)
}

/// The first image type among the MIME types a clipboard tool lists, one
/// per line.
fn offered_image(listed: &str) -> Option<(&'static str, &'static str)> {
    let listed: Vec<&str> = listed.lines().map(str::trim).collect();
    (IMAGE_TYPES.into_iter()).find(|(mime, _)| listed.contains(mime))
}

/// The bytes of AppleScript's printed data, such as `«data PNGf8950»`.
fn applescript_data(printed: &str) -> Option<Vec<u8>> {
    let hex = printed.trim().strip_prefix("«data ")?.strip_suffix('»')?;
    hex::decode(hex.get(4..)?).ok()
}

#[cfg(test)]
mod tests;
