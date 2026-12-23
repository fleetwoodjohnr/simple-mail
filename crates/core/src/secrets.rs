//! Passwords, tokens and the database key: the system keyring, or a file readable only by the
//! person when the desktop has no keyring.

use std::path::PathBuf;
use std::sync::Mutex;

use keyring_core::Entry;

use crate::{Error, Result};

const SERVICE: &str = "dev.simplemail.desktop";
/// Windows keeps at most 2560 bytes (1280 characters) per credential; OAuth tokens can be longer.
const CHUNK: usize = 1200;

pub enum Secrets {
    Keyring,
    /// A JSON file with mode 0600.
    File(PathBuf, Mutex<()>),
}

fn keyring_entry(id: &str) -> Result<Entry> {
    if keyring_core::get_default_store().is_none() {
        #[cfg(target_os = "linux")]
        let store = zbus_secret_service_keyring_store::Store::new();
        #[cfg(target_os = "windows")]
        let store = windows_native_keyring_store::Store::new();
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        keyring_core::set_default_store(store.map_err(|e| Error(format!("No system keyring: {e}")))?);
    }
    Entry::new(SERVICE, id).map_err(|e| Error(format!("Keyring: {e}")))
}

fn keyring_get(id: &str) -> Result<Option<String>> {
    match keyring_entry(id)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(e) => Err(Error(format!("Keyring: {e}"))),
    }
}

/// Reading can succeed where nothing can be saved (a keyring that was never set up), so both are
/// tried.
fn keyring_saves() -> bool {
    let Ok(entry) = keyring_entry("probe") else { return false };
    let ok = entry.set_password("ok").is_ok() && entry.get_password().is_ok_and(|v| v == "ok");
    let _ = entry.delete_credential();
    ok
}

fn keyring_delete(id: &str) -> Result<()> {
    match keyring_entry(id)?.delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
        Err(e) => Err(Error(format!("Keyring: {e}"))),
    }
}

impl Secrets {
    /// The keyring if it works, otherwise a protected file at `fallback`. A copy that has
    /// already fallen back stays with the file, so its database key is not lost. With `expected`
    /// (there is mail already and no file) the key can only be in the keyring, which at login may
    /// take a while to be ready.
    pub fn open(fallback: PathBuf, expected: bool) -> Self {
        if fallback.exists() {
            return Secrets::file(fallback);
        }
        for attempt in 0.. {
            // With mail already here the keyring is only read: a new key must never replace its key.
            if if expected { keyring_get("probe").is_ok() } else { keyring_saves() } {
                break;
            }
            if !expected {
                return Secrets::file(fallback);
            }
            if attempt == 30 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        Secrets::Keyring
    }

    pub fn file(path: PathBuf) -> Self {
        Secrets::File(path, Mutex::new(()))
    }

    pub fn in_keyring(&self) -> bool {
        matches!(self, Secrets::Keyring)
    }

    pub fn get(&self, id: &str) -> Result<Option<String>> {
        match self {
            Secrets::Keyring => {
                let Some(mut value) = keyring_get(id)? else { return Ok(None) };
                for n in 1.. {
                    match keyring_get(&format!("{id}#{n}"))? {
                        Some(part) => value.push_str(&part),
                        None => break,
                    }
                }
                Ok(Some(value))
            }
            Secrets::File(path, _) => Ok(read(path)?.remove(id)),
        }
    }

    pub fn set(&self, id: &str, value: &str) -> Result<()> {
        match self {
            Secrets::Keyring => {
                self.delete(id)?;
                let chars: Vec<char> = value.chars().collect();
                for (n, part) in chars.chunks(CHUNK).enumerate() {
                    let name = if n == 0 { id.to_string() } else { format!("{id}#{n}") };
                    let part: String = part.iter().collect();
                    keyring_entry(&name)?.set_password(&part).map_err(|e| Error(format!("Keyring: {e}")))?;
                }
                Ok(())
            }
            Secrets::File(path, lock) => {
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                let mut all = read(path)?;
                all.insert(id.into(), value.into());
                write(path, &all)
            }
        }
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        match self {
            Secrets::Keyring => {
                for n in 1.. {
                    let name = format!("{id}#{n}");
                    if keyring_get(&name)?.is_none() {
                        break;
                    }
                    keyring_delete(&name)?;
                }
                keyring_delete(id)
            }
            Secrets::File(path, lock) => {
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                let mut all = read(path)?;
                all.remove(id);
                write(path, &all)
            }
        }
    }
}

type Map = std::collections::BTreeMap<String, String>;

fn read(path: &std::path::Path) -> Result<Map> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e.into()),
    }
}

fn write(path: &std::path::Path, all: &Map) -> Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&temp)?.write_all(&serde_json::to_vec(all)?)?;
    std::fs::rename(temp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_fallback_keeps_secrets_private() {
        let dir = tempfile::tempdir().expect("temp");
        let s = Secrets::file(dir.path().join("secrets.json"));
        s.set("a", "one").expect("set");
        s.set("b", "two").expect("set");
        s.delete("a").expect("delete");
        assert_eq!((s.get("a").expect("get"), s.get("b").expect("get")), (None, Some("two".into())));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secrets.json")).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
