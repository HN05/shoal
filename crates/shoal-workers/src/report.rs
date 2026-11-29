//! What prints a worker's results: the context of the command that runs it,
//! which accepts only what that command declares it prints.
use anyhow::Result;

/// Prints `T` as the command that runs the worker declares it.
pub trait Report<T> {
    /// Print `value`, or `text` where the process prints text.
    fn report(&self, text: &str, value: T) -> Result<()>;

    /// Print `value` where the process prints JSON, and nothing otherwise.
    fn report_json(&self, value: T) -> Result<()>;
}
