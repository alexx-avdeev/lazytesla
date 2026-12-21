use std::fs;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::auth::oauth::{OAuthClient, TokenSet};
use crate::lock::{FileLock, TOKEN_LOCK};
use crate::error::{AppError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: DateTime<Utc>,
}

impl From<TokenSet> for StoredTokens {
    fn from(tokens: TokenSet) -> Self {
        Self {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            expires_at: tokens.expires_at,
        }
    }
}

const EXPIRY_MARGIN_SECS: i64 = 120;

/// The stored tokens, refreshed first when the access token has expired.
///
/// Returns `None` when nobody has signed in. The refresh runs under a file lock and
/// re-reads the store once it holds it: Tesla refresh tokens are single use, so two
/// lazytesla processes (the TUI and a `lazytesla status` poll) must not both spend one.
pub async fn fresh_tokens(oauth: &OAuthClient, store: &TokenStore) -> Result<Option<StoredTokens>> {
    let Some(stored) = store.load()? else {
        return Ok(None);
    };
    if !TokenStore::is_expired(&stored) {
        return Ok(Some(stored));
    }

    let _lock = FileLock::acquire_async(TOKEN_LOCK).await?;
    let Some(stored) = store.load()? else {
        return Ok(None);
    };
    if !TokenStore::is_expired(&stored) {
        return Ok(Some(stored));
    }

    let refreshed = StoredTokens::from(oauth.refresh(&stored.refresh_token).await?);
    store.save(&refreshed)?;
    Ok(Some(refreshed))
}

pub struct TokenStore {
    path: PathBuf,
}

impl TokenStore {
    pub fn new() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "lazytesla")
            .ok_or_else(|| AppError::Store("could not determine config directory".into()))?;

        fs::create_dir_all(dirs.config_dir())?;

        Ok(Self {
            path: dirs.config_dir().join("tokens.json"),
        })
    }

    pub fn load(&self) -> Result<Option<StoredTokens>> {
        if !self.path.exists() {
            return Ok(None);
        }

        let contents = fs::read_to_string(&self.path)?;
        let tokens = serde_json::from_str(&contents)
            .map_err(|err| AppError::Store(format!("invalid token file: {err}")))?;
        Ok(Some(tokens))
    }

    pub fn save(&self, tokens: &StoredTokens) -> Result<()> {
        let contents = serde_json::to_string_pretty(tokens)
            .map_err(|err| AppError::Store(format!("failed to serialize tokens: {err}")))?;

        crate::util::write_private_atomic(&self.path, &contents)?;
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        if self.path.exists() {
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }

    /// True when the access token has expired or is about to, so that a command started
    /// now does not run out of time halfway through.
    pub fn is_expired(tokens: &StoredTokens) -> bool {
        tokens.expires_at <= Utc::now() + chrono::Duration::seconds(EXPIRY_MARGIN_SECS)
    }

    #[cfg(test)]
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::{StoredTokens, TokenStore};

    #[test]
    fn saves_and_loads_tokens() {
        let dir = std::env::temp_dir().join(format!("lazytesla-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let path = dir.join("tokens.json");
        let store = TokenStore::with_path(path);
        let tokens = StoredTokens {
            access_token: "access".into(),
            refresh_token: "refresh".into(),
            expires_at: chrono::Utc::now() + Duration::hours(1),
        };

        store.save(&tokens).unwrap();
        let loaded = store.load().unwrap().expect("tokens should exist");

        assert_eq!(loaded.access_token, "access");
        assert_eq!(loaded.refresh_token, "refresh");
        assert!(!TokenStore::is_expired(&loaded));

        store.clear().unwrap();
        assert!(store.load().unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}