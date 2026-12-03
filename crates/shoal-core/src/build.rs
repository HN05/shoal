//! The kind of build that is running. Debug builds are development builds: they
//! share the user's home with the installed Shoal, so they leave its user-level
//! files, those outside the state directory, to it.
use std::sync::OnceLock;

use crate::env::Environment;

/// Whether this process may change user-level files, kept at startup.
static CHANGES_USER_FILES: OnceLock<bool> = OnceLock::new();

/// Keep what this process leaves to the installed Shoal, as `env`, the
/// environment it inherited, says: a release build changes user-level
/// files, a debug build only where `env` sets
/// [`DEV_USER_FILES`](crate::env::DEV_USER_FILES) to `1`, as tests in a
/// temporary home do; and which config directories are the user's own.
/// The first call decides.
pub fn keep_user_files_choice(env: &Environment) {
    let told = (env.var_os(crate::env::DEV_USER_FILES)).is_some_and(|value| value == "1");
    let _ = CHANGES_USER_FILES.set(!cfg!(debug_assertions) || told);
    crate::config_file::keep_user_config_dirs(env);
}

/// Whether this build may change user-level files, as
/// [`keep_user_files_choice`] kept it; a debug build that kept nothing
/// leaves them to the installed Shoal.
pub fn changes_user_files() -> bool {
    (CHANGES_USER_FILES.get().copied()).unwrap_or(!cfg!(debug_assertions))
}

/// Whether this build may change the files under `home`: the user's own
/// where [`changes_user_files`], and another home's, such as a test's
/// temporary one, always.
pub fn changes_files_under(home: &std::path::Path) -> bool {
    changes_user_files()
        || crate::fsutil::home::account_home()
            .is_some_and(|user| !crate::fsutil::same_directory(home, &user))
}
