use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn key(email: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(email.trim().to_lowercase().as_bytes())
    )
}

pub fn valid_email(email: &str) -> bool {
    let Some((name, domain)) = email.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !email.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[derive(Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub email: String,
    pub added_at: f64,
}

impl Account {
    pub fn key(&self) -> String {
        key(&self.email)
    }
    pub fn matches(&self, email: &str) -> bool {
        self.email.to_lowercase() == email.to_lowercase()
    }
}

// A tuple keeps compatibility with the original ["42.0%", reset_time] format.
#[derive(Serialize, Deserialize)]
pub struct Bucket(pub String, pub Option<i64>);

impl Bucket {
    pub fn percent(&self) -> Option<f64> {
        self.0.strip_suffix('%')?.parse().ok()
    }
}

pub fn valid_bucket(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    pub email: String,
    pub observed: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan_tier: String,
    pub buckets: BTreeMap<String, Bucket>,
}

impl Snapshot {
    pub fn valid(&self, email: &str) -> bool {
        self.email.to_lowercase() == email.to_lowercase()
            && !self.plan_tier.chars().any(char::is_control)
            && !self.buckets.is_empty()
            && self.buckets.iter().all(|(name, b)| {
                valid_bucket(name)
                    && !b.0.is_empty()
                    && !b.0.chars().any(char::is_control)
                    && (!b.0.ends_with('%')
                        || b.percent().is_some_and(|v| (0.0..=100.0).contains(&v)))
            })
    }
}

pub struct Store {
    pub home: PathBuf,
    pub registry: PathBuf,
    cache: PathBuf,
}

impl Store {
    pub fn new() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("Missing home directory.")?);
        ensure!(home.is_absolute(), "Expected an absolute home directory.");
        #[cfg(target_os = "macos")]
        let (data, cache) = (
            home.join("Library/Application Support"),
            home.join("Library/Caches"),
        );
        #[cfg(not(target_os = "macos"))]
        let (data, cache) = {
            let directory = |name: &str, fallback: &str| {
                std::env::var_os(name)
                    .map(PathBuf::from)
                    .filter(|dir| dir.is_absolute())
                    .unwrap_or_else(|| home.join(fallback))
            };
            (
                directory("XDG_DATA_HOME", ".local/share"),
                directory("XDG_CACHE_HOME", ".cache"),
            )
        };
        Ok(Self {
            registry: data.join("agyq/accounts.json"),
            cache: cache.join("agyq"),
            home,
        })
    }

    pub fn snapshot_path(&self, email: &str) -> PathBuf {
        self.cache.join(format!("{}.json", key(email)))
    }

    pub fn active_path(&self) -> PathBuf {
        self.cache.join("active.json")
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let records: Vec<Account> = read_json(&self.registry)
            .context("Cannot read accounts.json. Restore the file or run agyq purge to clear local data.")?
            .unwrap_or_default();
        let mut seen = HashSet::new();
        for account in &records {
            ensure!(
                valid_email(&account.email) && seen.insert(account.email.to_lowercase()),
                "Invalid accounts.json. Restore the file or run agyq purge to clear local data."
            );
        }
        Ok(records)
    }

    pub fn save(&self, records: &[Account]) -> Result<()> {
        unlink(&self.active_path())?;
        if records.is_empty() {
            return Ok(unlink(&self.registry)?);
        }
        write_json(&self.registry, records)
    }

    pub fn remove_snapshots(&self) -> Result<()> {
        for entry in fs::read_dir(&self.cache)? {
            let path = entry?.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if path.extension().is_some_and(|ext| ext == "json")
                && stem.len() == 64
                && stem
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            {
                unlink(&path)?;
            }
        }
        Ok(())
    }

    // A reader must not recreate a purged cache. Holding the file keeps flock live.
    pub fn lock(&self, exclusive: bool) -> io::Result<Option<File>> {
        if exclusive {
            private_dir(&self.cache)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(exclusive)
            .create(exclusive)
            .mode(0o600)
            .open(self.cache.join(".lock"));
        let file = match file {
            Err(e) if !exclusive && e.kind() == ErrorKind::NotFound => return Ok(None),
            f => f?,
        };
        let operation = if exclusive {
            libc::LOCK_EX
        } else {
            libc::LOCK_SH
        };
        // SAFETY: file owns this descriptor until the guard is dropped.
        while unsafe { libc::flock(file.as_raw_fd(), operation) } != 0 {
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
        Ok(Some(file))
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

pub fn read_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let bytes = read_bytes(path)?;
    Ok(bytes.as_deref().map(serde_json::from_slice).transpose()?)
}

pub fn write_json(path: &Path, data: &(impl Serialize + ?Sized)) -> Result<()> {
    write_atomic(path, &serde_json::to_vec(data)?)
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().context("Missing parent directory")?;
    private_dir(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(data)?;
    file.persist(path)?;
    Ok(())
}

pub fn unlink(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
