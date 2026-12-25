use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::store::{unlink, write_atomic, Store};

const HEADER: &str = "# agyq status line v1 ";

// The private wrapper holds only the information required to undo setup.
// Its contents must match before we replace or remove it.
#[derive(Serialize, Deserialize)]
struct Hook {
    binary: PathBuf,
    previous: Option<Value>,
    created_settings: bool,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn path_str(path: &Path) -> Result<&str> {
    path.to_str().context("Expected a UTF-8 installation path")
}

fn executable() -> Result<PathBuf> {
    let binary = std::env::current_exe()?;
    // Resolve a Homebrew keg to the stable opt path across upgrades.
    if let Some(cellar) = binary.ancestors().nth(4).filter(|p| p.ends_with("Cellar")) {
        let stable = cellar.with_file_name("opt").join("agyq/bin/agyq");
        if stable.canonicalize().ok() == binary.canonicalize().ok() {
            return Ok(stable);
        }
    }
    Ok(binary)
}

impl Hook {
    fn command(&self) -> Option<&str> {
        self.previous
            .as_ref()?
            .get("command")?
            .as_str()
            .filter(|s| !s.trim().is_empty())
    }

    fn render(&self) -> Result<String> {
        let mut script = format!("{HEADER}{}\n", serde_json::to_string(self)?);
        let binary = quote(path_str(&self.binary)?);
        if let Some(command) = self.command() {
            // AGY runs the original command using sh -c. Pass its stdin through
            // verbatim, even when agyq is missing or the cache is unavailable.
            script.push_str(&format!(
                "if [ -x {binary} ]; then\n  {binary} capture --passthrough\nelse\n  /bin/cat\nfi | /bin/sh -c {}\n",
                quote(command)
            ));
        } else {
            script.push_str(&format!("[ ! -x {binary} ] || exec {binary} capture\n"));
        }
        Ok(script)
    }

    fn installed(&self, command: &str) -> Value {
        let mut status = self.previous.clone().unwrap_or_else(|| json!({}));
        if self.command().is_none() {
            status["stack_with_default"] = json!(true);
        }
        status["command"] = json!(command);
        status
    }

    fn restore(&self, config: &mut Value) {
        // AGY may change padding, enabled or other options while installed.
        // Restore only the fields that setup still owns.
        let status = config["statusLine"].as_object_mut().unwrap();
        let restore_stack = self.command().is_none()
            && status.get("stack_with_default") == Some(&Value::Bool(true));
        let mut restore = |key: &str| {
            if let Some(original) = self.previous.as_ref().and_then(|value| value.get(key)) {
                status.insert(key.to_owned(), original.clone());
            } else {
                status.shift_remove(key);
            }
        };
        restore("command");
        if restore_stack {
            restore("stack_with_default");
        }
        if self.previous.is_none() && status.is_empty() {
            config.as_object_mut().unwrap().shift_remove("statusLine");
        }
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => ensure!(
            meta.is_file(),
            "Expected a regular file at {}",
            path.display()
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    Ok(Some(fs::read(path)?))
}

fn load_hook(bytes: &[u8]) -> Result<Hook> {
    let line = std::str::from_utf8(bytes)?
        .lines()
        .next()
        .unwrap_or_default();
    let data = line
        .strip_prefix(HEADER)
        .context("Unrecognized agyq-statusline.sh")?;
    let hook: Hook = serde_json::from_str(data)?;
    ensure!(
        hook.render()?.as_bytes() == bytes,
        "agyq-statusline.sh was edited. Review it before running setup."
    );
    Ok(hook)
}

pub fn run(store: &Store, flags: &[&str]) -> Result<()> {
    ensure!(
        flags.iter().all(|f| matches!(*f, "--remove" | "--dry-run")),
        "Usage: agyq setup [--remove] [--dry-run]"
    );
    let remove = flags.contains(&"--remove");
    let dry = flags.contains(&"--dry-run");
    let _guard = store.lock(!dry)?;
    let dir = store.home.join(".gemini/antigravity-cli");
    let settings = dir.join("settings.json");
    let script = dir.join("agyq-statusline.sh");
    let command = format!("/bin/sh {}", quote(path_str(&script)?));
    let original = read(&settings)?;
    let mut config: Value = serde_json::from_slice(original.as_deref().unwrap_or(b"{}"))
        .context("Invalid AGY settings.json")?;
    ensure!(
        config.is_object(),
        "Expected a JSON object in settings.json"
    );
    let status = config.get("statusLine").cloned();
    let linked = config["statusLine"]["command"].as_str() == Some(&command);
    let existing = read(&script)?;
    let mut hook = match existing.as_deref() {
        Some(bytes) => load_hook(bytes)?,
        None if remove && !linked => {
            println!("agyq is already disconnected.");
            return Ok(());
        }
        None => {
            ensure!(
                !linked,
                "Missing agyq-statusline.sh. Restore it before running setup."
            );
            if let Some(value) = &status {
                ensure!(
                    value.is_object()
                        && value.get("command").map_or(true, Value::is_string)
                        && value.get("type").map_or(true, |kind| kind == "command"),
                    "Unsupported statusLine. Check the AGY settings."
                );
                ensure!(
                    !value["command"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("agyq-statusline.sh"),
                    "An existing command already references agyq-statusline.sh."
                );
            }
            Hook {
                binary: executable()?,
                previous: status.clone(),
                created_settings: original.is_none(),
            }
        }
    };
    // A previous run may have stopped between the two atomic file updates.
    ensure!(
        linked || status == hook.previous,
        "AGY statusLine changed since setup. Review your settings before retrying."
    );
    if remove {
        if linked {
            hook.restore(&mut config);
        }
    } else {
        ensure!(
            config["statusLine"]["enabled"] != false,
            "Enable your status line in AGY before running setup."
        );
        hook.binary = executable()?;
        if !linked {
            config["statusLine"] = hook.installed(&command);
        }
    }
    let update_config = config.get("statusLine") != status.as_ref();
    let rendered = hook.render()?;
    if !remove && !update_config && existing.as_deref() == Some(rendered.as_bytes()) {
        println!("agyq is already connected.");
        return Ok(());
    }
    let action = if remove {
        "Restore the previous status line"
    } else if hook.command().is_some() {
        "Capture alongside the existing command"
    } else {
        "Capture alongside the built-in status line"
    };
    println!("{action} in {}", settings.display());
    if dry {
        return Ok(());
    }
    ensure!(
        read(&script)? == existing,
        "Status line script changed. Retry setup."
    );
    if !remove {
        write_atomic(&script, rendered.as_bytes())?;
    }
    if update_config {
        ensure!(
            read(&settings)? == original,
            "AGY settings changed. Retry setup."
        );
        if remove && hook.created_settings && config == json!({}) {
            unlink(&settings)?;
        } else {
            let mut data = serde_json::to_vec_pretty(&config)?;
            data.push(b'\n');
            write_atomic(&settings, &data)?;
        }
    }
    if remove {
        unlink(&script)?;
    }
    Ok(())
}
