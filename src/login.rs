use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::store::{key, now, read_json, valid_email, write_json, Account, Store};

type Version = (u64, i64, i64);

#[derive(Serialize, Deserialize)]
struct Login {
    version: Version,
    checked: f64,
    key: Option<String>,
}

fn email_from_status(text: &str) -> Option<String> {
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.next_if_eq(&'[').is_some() {
            chars.find(|v| ('@'..='~').contains(v));
        } else {
            plain.push(c);
        }
    }
    for line in plain.lines() {
        let mut words = line.split_whitespace();
        if ["signed", "in", "as"]
            .iter()
            .all(|w| words.next().is_some_and(|s| s.eq_ignore_ascii_case(w)))
        {
            let email = words
                .next()?
                .split(['(', ')'])
                .next()?
                .trim_end_matches('.');
            if valid_email(email) {
                return Some(email.to_owned());
            }
        }
    }
    None
}

impl Store {
    pub fn agy(&self) -> PathBuf {
        // Prefer the CLI selected by the shell. A status line can have a
        // smaller PATH than the interactive shell, so keep the local fallback.
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("agy"))
            .find(|file| {
                file.metadata()
                    .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
            })
            .unwrap_or_else(|| self.home.join(".local/bin/agy"))
    }

    pub fn login_version(&self) -> Option<Version> {
        // Only check metadata for cache invalidation. Identity comes from AGY.
        let info = fs::metadata(
            self.home
                .join(".gemini/antigravity-cli/antigravity-oauth-token-unified"),
        )
        .ok()?;
        Some((
            info.ino(),
            info.mtime() * 1_000_000_000 + info.mtime_nsec(),
            info.ctime() * 1_000_000_000 + info.ctime_nsec(),
        ))
    }

    pub fn signed_in_email(&self, timeout: u64) -> Option<String> {
        let mut child = Command::new(self.agy())
            .args(["login", "--status"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let mut stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::channel();
        // Drain the pipe while waiting so even verbose CLI output cannot block exit.
        std::thread::spawn(move || {
            let mut text = String::new();
            if stdout.read_to_string(&mut text).is_ok() {
                let _ = tx.send(text);
            }
        });
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => {
                    let text = rx
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .ok()?;
                    return email_from_status(&text);
                }
                Ok(Some(_)) => return None,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    pub fn remember(&self, version: Version, key: Option<String>) {
        if self.login_version() == Some(version) {
            let _ = write_json(
                &self.active_path(),
                &Login {
                    version,
                    checked: now(),
                    key,
                },
            );
        }
    }

    pub fn active_key(&self, records: &[Account], offline: bool) -> Option<String> {
        let version = self.login_version();
        if let Ok(Some(cached)) = read_json::<Login>(&self.active_path()) {
            if Some(cached.version) == version && (0.0..300.0).contains(&(now() - cached.checked)) {
                return cached.key;
            }
        }
        if offline {
            return None;
        }
        // Keep the sign-in check outside the lock shared with the collector.
        let email = self.signed_in_email(3)?;
        if version != self.login_version() {
            return None;
        }
        let active = records
            .iter()
            .any(|r| r.matches(&email))
            .then(|| key(&email));
        if let (Some(version), Ok(_guard)) = (version, self.lock(true)) {
            if self.accounts().is_ok_and(|current| current == records) {
                self.remember(version, active.clone());
            }
        }
        active
    }
}
