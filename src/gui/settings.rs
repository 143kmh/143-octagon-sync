//! Explicit local permission, separate from the credential kept by the OS vault.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preferences {
    version: u8,
    pub(super) restore_credential: bool,
    pub(super) grant: Option<Grant>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    source: PathBuf,
    binding: String,
    pub(super) relay: bool,
    pub(super) running: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            restore_credential: true,
            grant: None,
        }
    }
}

fn binding(token: &str, source: &Path, relay: bool) -> String {
    let mut h = Sha256::new();
    // Preserve old direct-only grants; old plaintext-relay approval
    // never authorizes automatic HTTPS through the new encrypted route.
    if relay { h.update(b"143-octagon-sync/normal-consent/ru-ohttp-v1\0"); }
    else { h.update(b"143-octagon-sync/normal-consent/v1\0"); }
    h.update(token.as_bytes());
    let path = source.as_os_str().as_encoded_bytes();
    h.update((path.len() as u64).to_le_bytes());
    h.update(path);
    h.update([u8::from(relay)]);
    format!("{:x}", h.finalize())
}

impl Grant {
    pub(super) fn new(source: PathBuf, token: &str, relay: bool) -> Self {
        let binding = binding(token, &source, relay);
        Self {
            source,
            binding,
            relay,
            running: true,
        }
    }

    pub(super) fn matches_token(&self, token: &str) -> bool {
        super::super::valid_token(token) && self.binding == binding(token, &self.source, self.relay)
    }

    pub(super) fn approved_source(&self, relay: bool) -> Option<PathBuf> {
        if relay != self.relay {
            return None;
        }
        super::super::discovery::canonical_normal(&self.source).filter(|path| path == &self.source)
    }
}

pub(super) fn preferences_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")));
    Some(
        base.filter(|p| p.is_absolute())?
            .join("143-octagon-sync/desktop.json"),
    )
}

// Keep the lifetime of this OS lock equal to the GUI process. The lock file
// has no content, is not "stale" after a crash, and does not block the CLI.
pub(super) fn lock_desktop(path: &Path) -> io::Result<fs::File> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    create_private_dir(parent)?;
    let file = fs::OpenOptions::new().write(true).create(true).truncate(false)
        .open(parent.join(".desktop.lock"))?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}
fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

const MAX_BYTES: u64 = 32 * 1024;

impl Preferences {
    pub(super) fn load(path: &Path) -> io::Result<Self> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        if !metadata.is_file() || metadata.len() > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid desktop preferences file",
            ));
        }
        let mut data = Vec::new();
        fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut data)?;
        let settings: Self = serde_json::from_slice(&data)?;
        if settings.version != 1 || data.len() as u64 > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported desktop preferences",
            ));
        }
        Ok(settings)
    }

    pub(super) fn save(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        create_private_dir(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        let data = serde_json::to_vec(self)?;
        if data.len() as u64 > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Desktop preferences exceed limit",
            ));
        }
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

pub(super) fn retry_after(attempt: u8) -> std::time::Duration {
    std::time::Duration::from_secs(3 * (1u64 << attempt.min(5)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_roundtrip_only_matching_credential_scope_and_route() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("game/Trainer/Statistics/Normal");
        fs::create_dir_all(&source).unwrap();
        let source = source.canonicalize().unwrap();
        let file = dir.path().join("state/desktop.json");
        let secret = "a".repeat(64);
        let mut cfg = Preferences::default();
        cfg.grant = Some(Grant::new(source.clone(), &secret, true));
        cfg.save(&file).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains(&secret));
        let cfg = Preferences::load(&file).unwrap();
        let g = cfg.grant.unwrap();
        assert!(g.matches_token(&secret));
        assert!(!g.matches_token(&"b".repeat(64)));
        assert_eq!(g.approved_source(true), Some(source.clone()));
        assert_eq!(g.approved_source(false), None);
        let mut altered = g.clone();
        altered.relay = false;
        assert!(!altered.matches_token(&secret));
        let another = dir.path().join("another/Trainer/Statistics/Normal");
        fs::create_dir_all(&another).unwrap();
        altered.relay = true;
        altered.source = another.canonicalize().unwrap();
        assert!(altered.approved_source(true).is_some());
        assert!(!altered.matches_token(&secret));
        fs::rename(&source, source.with_file_name("Moved")).unwrap();
        assert_eq!(g.approved_source(true), None);
    }

    #[test]
    fn desktop_has_one_writer_per_profile_and_releases_lock_on_exit() {
        let profile = tempfile::tempdir().unwrap();
        let file = profile.path().join("desktop.json");
        let lease = lock_desktop(&file).unwrap();
        assert_eq!(lock_desktop(&file).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        let other = profile.path().join("other/desktop.json");
        assert!(lock_desktop(&other).is_ok());
        drop(lease);
        assert!(lock_desktop(&file).is_ok());
    }

    #[test]
    fn pause_and_forget_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desktop.json");
        let mut cfg = Preferences::load(&file).unwrap();
        assert!(cfg.grant.is_none());
        cfg.grant = Some(Grant::new(dir.path().to_owned(), &"a".repeat(64), false));
        cfg.grant.as_mut().unwrap().running = false;
        cfg.save(&file).unwrap();
        let mut cfg = Preferences::load(&file).unwrap();
        assert!(!cfg.grant.as_ref().unwrap().running);
        cfg.grant = None;
        cfg.restore_credential = false;
        cfg.save(&file).unwrap();
        let cfg = Preferences::load(&file).unwrap();
        assert!(!cfg.restore_credential);
        assert!(cfg.grant.is_none());
        fs::write(&file, b"{broken").unwrap();
        assert!(Preferences::load(&file).is_err());
    }
}
