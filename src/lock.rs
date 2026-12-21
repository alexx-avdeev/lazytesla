//! Advisory file locks shared by every lazytesla process.
//!
//! The TUI and the headless commands (`lazytesla status`, `lazytesla run`) can run at the
//! same time and share the files in the config directory. A lock is held for as long as the
//! [`FileLock`] is alive and is released by the OS if the process dies.

use std::fs::{File, OpenOptions};

use directories::ProjectDirs;

use crate::error::{AppError, Result};

/// Held while refreshing the OAuth tokens.
pub const TOKEN_LOCK: &str = "tokens.lock";
/// Held while a vehicle command runs.
pub const COMMAND_LOCK: &str = "commands.lock";

#[derive(Debug)]
pub struct FileLock {
    _file: File,
}

impl FileLock {
    /// Block until the lock named `name` in the config directory is free, then take it.
    pub fn acquire(name: &str) -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "lazytesla")
            .ok_or_else(|| AppError::Store("could not determine config directory".into()))?;
        std::fs::create_dir_all(dirs.config_dir())?;

        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dirs.config_dir().join(name))?;
        file.lock()?;
        Ok(Self { _file: file })
    }

    /// [`Self::acquire`] without blocking the async runtime while waiting.
    pub async fn acquire_async(name: &'static str) -> Result<Self> {
        tokio::task::spawn_blocking(move || Self::acquire(name))
            .await
            .map_err(|err| AppError::Store(format!("lock task failed: {err}")))?
    }
}
