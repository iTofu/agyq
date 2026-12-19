use std::io::{self, Read, Write};

use anyhow::Result;
use chrono::DateTime;
use serde_json::Value;

use crate::store::{
    now, read_json, valid_bucket, valid_email, write_json, Bucket, Snapshot, Store,
};

fn reset_time(entry: &Value, observed: f64) -> Option<i64> {
    if let Some(when) = entry["reset_time"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .filter(|date| date.timestamp() > 0)
    {
        return Some(when.timestamp());
    }
    let seconds = entry["reset_in_seconds"].as_f64()?;
    (0.0..31_622_400.0)
        .contains(&seconds)
        .then_some((observed + seconds) as i64)
}

fn remaining(entry: &Value) -> Option<String> {
    if let Some(fraction) = entry["remaining_fraction"]
        .as_f64()
        .filter(|v| (0.0..=1.0).contains(v))
    {
        return Some(format!("{:.1}%", fraction * 100.0));
    }
    let amount = entry["remaining_amount"].as_f64().filter(|v| *v >= 0.0)?;
    // Keep the same six significant digits as the Swift collector.
    let mut buffer = [0u8; 48];
    // SAFETY: the fixed format takes one double and the size matches the buffer.
    let len = unsafe {
        libc::snprintf(
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            c"%g units".as_ptr(),
            amount,
        )
    };
    std::str::from_utf8(buffer.get(..len as usize)?)
        .ok()
        .map(str::to_owned)
}

fn snapshot(input: &Value, observed: f64) -> Option<Snapshot> {
    if input["agent_state"] == "authenticating" {
        return None;
    }
    let email = input["email"].as_str()?.trim();
    if !valid_email(email) {
        return None;
    }
    let mut buckets = std::collections::BTreeMap::new();
    for (name, entry) in input["quota"].as_object()? {
        if !valid_bucket(name) || entry["disabled"] == true {
            continue;
        }
        if let Some(left) = remaining(entry) {
            buckets.insert(name.clone(), Bucket(left, reset_time(entry, observed)));
        }
    }
    let plan_tier = input["plan_tier"]
        .as_str()
        .map(str::trim)
        .filter(|v| !v.chars().any(char::is_control))
        .unwrap_or_default()
        .to_owned();
    if buckets.is_empty() {
        return None;
    }
    Some(Snapshot {
        email: email.to_owned(),
        observed,
        plan_tier,
        buckets,
    })
}

fn equivalent(old: &Bucket, new: &Bucket, age: f64, observed: f64) -> bool {
    match (old.1, new.1) {
        (None, None) => old.0 == new.0,
        (Some(a), Some(b)) if a.abs_diff(b) <= 2 => {
            let live = a as f64 > observed;
            if live != (b as f64 > observed) {
                return false;
            }
            if old.0 == new.0 {
                return true;
            }
            // Suppress small upward jitter between sessions for at most a minute.
            let (Some(before), Some(after)) = (old.percent(), new.percent()) else {
                return false;
            };
            age < 60.0 && live && before > 0.0 && after > before && after <= before + 1.0
        }
        _ => false,
    }
}

fn reuse(old: &Snapshot, new: &Snapshot) -> bool {
    let age = new.observed - old.observed;
    age < 300.0
        && old.plan_tier == new.plan_tier
        && old.buckets.len() == new.buckets.len()
        && new.buckets.iter().all(|(name, bucket)| {
            old.buckets
                .get(name)
                .is_some_and(|previous| equivalent(previous, bucket, age, new.observed))
        })
}

pub fn run(passthrough: bool) -> Result<()> {
    let observed = now();
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes)?;
    if passthrough {
        // Preserve the original input even if the event is incomplete or the
        // collector cannot write its cache. Some renderers close stdin early.
        let mut output = io::stdout().lock();
        let _ = output.write_all(&bytes).and_then(|_| output.flush());
    }
    let Some(new) = snapshot(&serde_json::from_slice(&bytes)?, observed) else {
        return Ok(());
    };
    let store = Store::new()?;
    if !store.registry.exists() {
        return Ok(());
    }
    let _lock = store.lock(true)?;
    // Recheck membership after locking, including remove/add cycles.
    if !store
        .accounts()?
        .iter()
        .any(|a| a.matches(&new.email) && a.added_at <= observed)
    {
        return Ok(());
    }
    let path = store.snapshot_path(&new.email);
    if let Ok(Some(old)) = read_json::<Snapshot>(&path) {
        if old.valid(&new.email) && (old.observed > observed || reuse(&old, &new)) {
            return Ok(());
        }
    }
    write_json(&path, &new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplication_never_crosses_a_reset() {
        let bucket = |reset| Bucket("30.0%".to_string(), Some(reset));
        let expired = bucket(100);
        let live = bucket(102);
        assert!(!equivalent(&expired, &live, 30.0, 100.0));
        assert!(!equivalent(&live, &expired, 30.0, 100.0));
        assert!(equivalent(&live, &bucket(101), 30.0, 100.0));
        assert!(equivalent(&expired, &bucket(99), 30.0, 100.0));
    }
}
