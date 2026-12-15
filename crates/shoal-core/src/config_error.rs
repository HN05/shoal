//! Validation errors identify the setting runtime readers may skip.
use anyhow::Result;

pub(crate) fn context(path: &str) -> Setting {
    Setting {
        paths: vec![path.split('.').map(str::to_owned).collect()],
        message: None,
    }
}

#[derive(Debug)]
pub(crate) struct Setting {
    pub(crate) paths: Vec<Vec<String>>,
    message: Option<String>,
}

impl std::fmt::Display for Setting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.message {
            Some(message) => f.write_str(message),
            None => f.write_str(
                &self
                    .paths
                    .iter()
                    .map(|path| path.join("."))
                    .collect::<Vec<_>>()
                    .join(" or "),
            ),
        }
    }
}
impl std::error::Error for Setting {}

pub(crate) fn at<T>(path: &[&str], result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        if error.downcast_ref::<Setting>().is_some() {
            error
        } else {
            let message = error.to_string();
            error.context(Setting {
                paths: vec![path.iter().map(|key| (*key).to_owned()).collect()],
                message: Some(message),
            })
        }
    })
}

pub(crate) fn key<T>(path: &str, result: Result<T>) -> Result<T> {
    at(&path.split('.').collect::<Vec<_>>(), result)
}

pub(crate) fn ensure(path: &str, condition: bool, reason: std::fmt::Arguments<'_>) -> Result<()> {
    if condition {
        return Ok(());
    }
    key(path, Err(anyhow::anyhow!(reason.to_string())))
}

pub(crate) fn ensure_combination(
    paths: &[&[&str]],
    condition: bool,
    reason: std::fmt::Arguments<'_>,
) -> Result<()> {
    if condition {
        return Ok(());
    }
    let message = reason.to_string();
    let error = anyhow::anyhow!(message.clone());
    Err(error.context(Setting {
        paths: paths
            .iter()
            .map(|path| path.iter().map(|key| (*key).to_owned()).collect())
            .collect(),
        message: Some(message),
    }))
}
