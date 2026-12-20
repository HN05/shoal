use anyhow::Result;

pub trait Report<T> {
    fn report(&self, text: &str, value: T) -> Result<()>;

    /// Prints nothing where the process prints text.
    fn report_json(&self, value: T) -> Result<()>;
}
