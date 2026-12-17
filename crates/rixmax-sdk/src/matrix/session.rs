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
use tempfile::NamedTempFile;
use url::Url;

// A single atomic replacement keeps the passphrase and rotated tokens together.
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
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        match fs::read(dir.join("session.json")) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn write(&self, dir: &Path) -> Result<()> {
        let mut file = NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(dir.join("session.json"))?;
        Ok(())
    }

    pub fn save(dir: &Path, client: &Client, passphrase: &str) -> Result<()> {
        Self {
            homeserver: client.homeserver(),
            passphrase: passphrase.to_owned(),
            auth: match client.session().context("No active session")? {
                AuthSession::OAuth(s) => Credentials::OAuth(*s),
                AuthSession::Matrix(s) => Credentials::Matrix(s),
                _ => anyhow::bail!("Unsupported authentication method"),
            },
        }
        .write(dir)
    }

    pub fn callbacks(dir: &Path, client: &Client, passphrase: String) -> Result<()> {
        let load_dir = dir.to_owned();
        let save_dir = dir.to_owned();
        client.set_session_callbacks(
            Box::new(move |_| {
                Ok(
                    match Self::load(&load_dir)?.context("Session missing")?.auth {
                        Credentials::OAuth(s) => s.user.tokens,
                        Credentials::Matrix(s) => s.tokens,
                    },
                )
            }),
            Box::new(move |c| Ok(Self::save(&save_dir, &c, &passphrase)?)),
        )?;
        Ok(())
    }
}

pub(super) fn clear(dir: &Path) -> Result<()> {
    for result in [
        fs::remove_file(dir.join("session.json")),
        fs::remove_dir_all(dir.join("store")),
    ] {
        if let Err(e) = result
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_session_roundtrip_and_rotation() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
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
        s.write(dir).unwrap();
        oauth.user.tokens.access_token = "second".into();
        s.auth = Credentials::OAuth(oauth.clone());
        s.write(dir).unwrap();
        let restored = Session::load(dir).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(restored).unwrap(),
            serde_json::to_value(&s).unwrap()
        );
        s.auth = Credentials::Matrix(MatrixSession {
            meta: oauth.user.meta,
            tokens: oauth.user.tokens,
        });
        s.write(dir).unwrap();
        assert!(matches!(
            Session::load(dir).unwrap().unwrap().auth,
            Credentials::Matrix(_)
        ));
        assert_eq!(
            fs::metadata(dir.join("session.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::create_dir(dir.join("store")).unwrap();
        clear(dir).unwrap();
        assert!(Session::load(dir).unwrap().is_none());
        assert!(!dir.join("store").exists());
    }
}
