use std::time::Duration;

use anyhow::Result;

use super::LoginManager;

pub enum Unsupported {}

pub async fn connect() -> Option<Unsupported> {
    None
}

impl LoginManager for Unsupported {
    type Lock = ();

    async fn delay_shutdown(&self) -> Result<()> {
        match *self {}
    }

    async fn delay_limit(&self) -> Duration {
        match *self {}
    }

    async fn announcement(&mut self) -> Option<bool> {
        match *self {}
    }
}
