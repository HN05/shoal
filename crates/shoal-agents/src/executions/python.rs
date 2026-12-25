use crate::Agents;
use crate::fsutil::off_runtime;
use crate::log;

impl Agents {
    /// Runs before every start and restart, since anything may have removed or
    /// changed the package.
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
