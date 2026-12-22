use crate::Agents;
use crate::fsutil::off_runtime;
use crate::log;

impl Agents {
    /// Install the Python package an agent imports, as this release gives
    /// it, before the agent starts or starts again, whatever removed or
    /// changed it since.
    pub(crate) async fn install_python(&self) {
        let state = self.paths.state.clone();
        let commands = self.python.clone();
        let installed = off_runtime::run_io(move || shoal_core::python::install(&state, &commands));
        if let Err(error) = installed.await {
            log!("Python package: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
