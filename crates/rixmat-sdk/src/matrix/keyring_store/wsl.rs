//! WSL has no desktop login to unlock Secret Service. Use the Windows login
//! instead. Only the fixed script goes on the command line, never the session.
use super::{FileStore, SecretStore};
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const PREFIX: &str = "dpapi:v1:";
const POWERSHELL: &str = "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";

pub(super) fn detected() -> bool {
    std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|release| release.to_ascii_lowercase().contains("microsoft"))
}

pub(super) struct Dpapi(pub(super) FileStore);

impl SecretStore for Dpapi {
    fn get(&self) -> Result<Option<String>> {
        let Some(saved) = self.0.get()? else {
            return Ok(None);
        };
        if let Some(blob) = saved.strip_prefix(PREFIX) {
            return transform(blob, UNPROTECT).map(Some);
        }
        // Only migrate a plain JSON session, never re-encrypt an unknown format.
        ensure!(
            matches!(serde_json::from_str(&saved), Ok(serde_json::Value::Object(_))),
            "Unknown saved session format"
        );
        self.set(&saved)?;
        Ok(Some(saved))
    }

    fn set(&self, secret: &str) -> Result<()> {
        let blob = transform(secret, PROTECT)?;
        self.0.set(&format!("{PREFIX}{blob}"))
    }

    fn delete(&self) -> Result<()> {
        self.0.delete()
    }
}

const PROTECT: &str = r#"
$blob = [Security.Cryptography.ProtectedData]::Protect($bytes, $null, $scope)
[Console]::Write([Convert]::ToBase64String($blob))
"#;
const UNPROTECT: &str = r#"
$blob = [Convert]::FromBase64String([Text.Encoding]::ASCII.GetString($bytes))
$plain = [Security.Cryptography.ProtectedData]::Unprotect($blob, $null, $scope)
[Console]::OpenStandardOutput().Write($plain, 0, $plain.Length)
"#;

fn transform(input: &str, operation: &str) -> Result<String> {
    let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
$scope = [Security.Cryptography.DataProtectionScope]::CurrentUser
$buffer = New-Object IO.MemoryStream
[Console]::OpenStandardInput().CopyTo($buffer)
$bytes = $buffer.ToArray()
"#;
    let mut child = Command::new(POWERSHELL)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("{script}{operation}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Cannot start Windows PowerShell. Check WSL interoperability and /mnt/c")?;
    let mut stdin = child.stdin.take().context("Missing PowerShell input pipe")?;
    let written = stdin.write_all(input.as_bytes());
    drop(stdin);
    let output = child.wait_with_output()?;
    written?;
    ensure!(
        output.status.success() && !output.stdout.is_empty(),
        "Windows DPAPI failed. Check your Windows account and saved session"
    );
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_session_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let store = Dpapi(FileStore::new(dir.path()));
        for data in ["dpapi:v2:future", "{broken"] {
            store.0.set(data).unwrap();
            assert!(store.get().is_err());
            assert_eq!(store.0.get().unwrap().as_deref(), Some(data));
        }
    }

    #[test]
    #[ignore = "requires WSL with Windows interoperability"]
    fn wsl_session_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let file = FileStore::new(dir.path());
        let store = super::super::open(dir.path()).unwrap();
        assert!(store.get().unwrap().is_none());
        let session = r#"{"token":"private 🦀 $HOME"}"#;
        file.set(session).unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some(session));
        let encrypted = file.get().unwrap().unwrap();
        assert!(encrypted.starts_with(PREFIX));
        assert!(!encrypted.contains("private"));
        assert_eq!(store.get().unwrap().as_deref(), Some(session));
        store.set("rotated").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("rotated"));
        file.set("dpapi:v1:broken").unwrap();
        assert!(store.get().is_err());
        assert_eq!(file.get().unwrap().as_deref(), Some("dpapi:v1:broken"));
        store.delete().unwrap();
        assert!(store.get().unwrap().is_none());
    }
}
