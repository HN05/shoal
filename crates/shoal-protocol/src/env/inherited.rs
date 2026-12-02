//! Reads the environment a process inherited, once, as its entry point
//! starts.
use super::Environment;

impl Environment {
    /// The environment this process inherited. Call it once, in the entry
    /// point, and pass the value down.
    pub fn inherited() -> Self {
        std::env::vars_os().collect()
    }
}
