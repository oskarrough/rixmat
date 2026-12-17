use anyhow::{Context, Result};
use matrix_sdk::{
    AuthSession, Client,
    authentication::{matrix::MatrixSession, oauth::OAuthSession},
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};
use url::Url;

use super::keyring_store::{SecretStore, Secrets};

// One secret keeps the passphrase and rotated tokens together.
#[derive(Serialize, Deserialize)]
pub(super) struct Session {
    pub homeserver: Url,
    pub passphrase: String,
    pub auth: Credentials,
}

#[derive(Serialize, Deserialize)]
pub(super) enum Credentials {
    OAuth(OAuthSession),
    Matrix(MatrixSession),
}

impl From<Credentials> for AuthSession {
    fn from(value: Credentials) -> Self {
        match value {
            Credentials::OAuth(s) => s.into(),
            Credentials::Matrix(s) => s.into(),
        }
    }
}

/// `dir`, or `$XDG_DATA_HOME/rixmax`, created private to this user.
pub(super) fn data_dir(dir: Option<PathBuf>) -> Result<PathBuf> {
    let dir = match dir {
        Some(dir) => dir,
        None => env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .context("No data directory configured")?
            .join("rixmax"),
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

impl Session {
    pub fn load(store: &dyn SecretStore) -> Result<Option<Self>> {
        store
            .get()?
            .map(|json| serde_json::from_str(&json).context("Saved session is corrupt"))
            .transpose()
    }

    fn write(&self, store: &dyn SecretStore) -> Result<()> {
        store.set(&serde_json::to_string(self)?)
    }

    pub fn save(store: &dyn SecretStore, client: &Client, passphrase: &str) -> Result<()> {
        Self {
            homeserver: client.homeserver(),
            passphrase: passphrase.to_owned(),
            auth: match client.session().context("No active session")? {
                AuthSession::OAuth(s) => Credentials::OAuth(*s),
                AuthSession::Matrix(s) => Credentials::Matrix(s),
                _ => anyhow::bail!("Unsupported authentication method"),
            },
        }
        .write(store)
    }

    pub fn callbacks(store: &Secrets, client: &Client, passphrase: String) -> Result<()> {
        let load = store.clone();
        let save = store.clone();
        client.set_session_callbacks(
            Box::new(move |_| {
                Ok(
                    match Self::load(&*load)?.context("Session missing")?.auth {
                        Credentials::OAuth(s) => s.user.tokens,
                        Credentials::Matrix(s) => s.tokens,
                    },
                )
            }),
            Box::new(move |c| Ok(Self::save(&*save, &c, &passphrase)?)),
        )?;
        Ok(())
    }
}

pub(super) fn clear(dir: &Path, store: &dyn SecretStore) -> Result<()> {
    store.delete()?;
    match fs::remove_dir_all(dir.join("store")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::keyring_store::MemoryStore;
    #[test]
    fn private_session_roundtrip_and_rotation() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let store = MemoryStore::default();
        let mut oauth: OAuthSession = serde_json::from_value(serde_json::json!({
            "client_id":"client", "user_id":"@test:matrix.org", "device_id":"ABC",
            "access_token":"first", "refresh_token":"refresh"
        }))
        .unwrap();
        let mut s = Session {
            homeserver: "https://matrix-client.matrix.org".parse().unwrap(),
            passphrase: "pass".into(),
            auth: Credentials::OAuth(oauth.clone()),
        };
        s.write(&store).unwrap();
        oauth.user.tokens.access_token = "second".into();
        s.auth = Credentials::OAuth(oauth.clone());
        s.write(&store).unwrap();
        let restored = Session::load(&store).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(restored).unwrap(),
            serde_json::to_value(&s).unwrap()
        );
        s.auth = Credentials::Matrix(MatrixSession {
            meta: oauth.user.meta,
            tokens: oauth.user.tokens,
        });
        s.write(&store).unwrap();
        assert!(matches!(
            Session::load(&store).unwrap().unwrap().auth,
            Credentials::Matrix(_)
        ));
        fs::create_dir(dir.join("store")).unwrap();
        clear(dir, &store).unwrap();
        assert!(Session::load(&store).unwrap().is_none());
        assert!(!dir.join("store").exists());
    }
}
