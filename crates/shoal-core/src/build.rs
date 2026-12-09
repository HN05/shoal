use std::sync::OnceLock;

use crate::env::Environment;

static CHANGES_USER_FILES: OnceLock<bool> = OnceLock::new();

pub fn keep_user_files_choice(env: &Environment) {
    let told = (env.var_os(crate::env::DEV_USER_FILES)).is_some_and(|value| value == "1");
    let _ = CHANGES_USER_FILES.set(!cfg!(debug_assertions) || told);
    crate::config_file::keep_user_config_dirs(env);
}

pub fn changes_user_files() -> bool {
    (CHANGES_USER_FILES.get().copied()).unwrap_or(!cfg!(debug_assertions))
}

pub fn changes_files_under(home: &std::path::Path) -> bool {
    changes_user_files()
        || crate::fsutil::home::account_home()
            .is_some_and(|user| !crate::fsutil::same_directory(home, &user))
}
