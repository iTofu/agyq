use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_agyq");
const EMAIL: &str = "alice@example.org";

struct Sandbox {
    _temp: TempDir,
    home: PathBuf,
    settings: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("Demo's home");
        let settings = home.join(".gemini/antigravity-cli/settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        Self {
            _temp: temp,
            home,
            settings,
        }
    }

    fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("COLUMNS", "120")
            .current_dir(&self.home);
        cmd
    }

    fn run(&self, args: &[&str], input: &str) -> String {
        let output = pipe(self.command(BIN).args(args), input);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn settings(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.settings).unwrap()).unwrap()
    }

    fn registry(&self) -> PathBuf {
        #[cfg(target_os = "macos")]
        let data = self.home.join("Library/Application Support");
        #[cfg(not(target_os = "macos"))]
        let data = self.home.join(".local/share");
        data.join("agyq/accounts.json")
    }

    fn cache(&self) -> PathBuf {
        #[cfg(target_os = "macos")]
        let cache = self.home.join("Library/Caches");
        #[cfg(not(target_os = "macos"))]
        let cache = self.home.join(".cache");
        cache.join("agyq")
    }

    fn list(&self) -> String {
        self.run(&["--offline"], "")
    }

    fn capture(&self, quota: Value) {
        let event = json!({"email":EMAIL, "quota":quota});
        self.run(&["capture"], &event.to_string());
    }

    fn wait_for_usage(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.list().contains("75%") {
            assert!(Instant::now() < deadline, "missing status line event");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn pipe(cmd: &mut Command, data: &str) -> Output {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(data.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn setup_and_remove_are_reversible() {
    let s = Sandbox::new();
    s.run(&["setup", "--dry-run"], "");
    assert_eq!(
        fs::read_dir(s.settings.parent().unwrap()).unwrap().count(),
        0
    );
    s.run(&["setup"], "");
    let settings = s.settings();
    assert_eq!(settings["statusLine"]["stack_with_default"], true);
    assert!(s.run(&["setup"], "").contains("already connected"));
    s.run(&["add", EMAIL], "");
    let event = json!({"email":EMAIL,"quota":{"gemini-5h":{"remaining_fraction":0.25}}});
    let cmd = settings["statusLine"]["command"].as_str().unwrap();
    let output = pipe(s.command("/bin/sh").args(["-c", cmd]), &event.to_string());
    assert!(output.status.success() && output.stdout.is_empty());
    s.wait_for_usage();
    s.run(&["setup", "--remove", "--dry-run"], "");
    assert_eq!(s.settings(), settings);
    s.run(&["setup", "--remove"], "");
    assert!(!s.settings.exists());
    s.run(&["setup", "--remove"], "");
    assert!(s.list().contains("75%"));
}

#[test]
fn preserves_existing_output_and_unrelated_settings() {
    let s = Sandbox::new();
    let original =
        json!({"type":"command","command":"printf '%s\\n' 'hello world'; cat","padding":2});
    fs::write(
        &s.settings,
        json!({"statusLine":original,"other":"before"}).to_string(),
    )
    .unwrap();
    s.run(&["setup"], "");
    let mut config = s.settings();
    assert_eq!(config["statusLine"]["padding"], 2);
    s.run(&["add", EMAIL], "");
    let data = json!({"email":EMAIL,"quota":{"gemini-5h":{"remaining_fraction":0.25}}}).to_string();
    let cmd = config["statusLine"]["command"].as_str().unwrap();
    let output = pipe(s.command("/bin/sh").args(["-c", cmd]), &data);
    assert!(output.status.success());
    assert_eq!(output.stdout, format!("hello world\n{data}").as_bytes());
    s.wait_for_usage();
    config["other"] = json!("after");
    fs::write(&s.settings, config.to_string()).unwrap();
    s.run(&["setup", "--remove"], "");
    assert_eq!(s.settings(), json!({"statusLine":original,"other":"after"}));
}

#[test]
fn protects_manual_edits_and_invalid_settings() {
    let s = Sandbox::new();
    for bad in ["{", "[]", r#"{"statusLine":{"enabled":false}}"#] {
        fs::write(&s.settings, bad).unwrap();
        assert!(!s
            .command(BIN)
            .arg("setup")
            .output()
            .unwrap()
            .status
            .success());
        assert_eq!(fs::read_to_string(&s.settings).unwrap(), bad);
    }
    fs::remove_file(&s.settings).unwrap();
    s.run(&["setup"], "");
    let edit = json!({"statusLine":{"command":"echo changed"}}).to_string();
    fs::write(&s.settings, &edit).unwrap();
    for args in [vec!["setup"], vec!["setup", "--remove"]] {
        assert!(!s.command(BIN).args(args).output().unwrap().status.success());
        assert_eq!(fs::read_to_string(&s.settings).unwrap(), edit);
    }
}

#[test]
fn only_registered_accounts_are_captured_and_removal_renumbers() {
    let s = Sandbox::new();
    let quota = json!({"gemini-5h":{"remaining_fraction":0.25}});
    s.capture(quota.clone());
    s.run(&["add", EMAIL], "");
    s.run(&["add", "ALICE@example.org"], "");
    assert!(s.list().contains("Waiting"));
    s.capture(quota.clone());
    assert!(s.list().contains("75%"));
    s.run(&["add", "bob@example.org"], "");
    s.run(&["rm", "1"], "n\n");
    assert!(s.list().contains("2  bob"));
    s.run(&["rm", "1"], "y\n");
    assert!(s.list().contains("1  bob"));
    s.capture(quota);
    s.run(&["add", EMAIL], "");
    assert!(!s.list().contains("75%"));
    s.run(&["purge"], "yes\n");
    assert!(s.list().contains("No accounts"));
}

#[test]
fn reset_is_a_view_until_a_fresh_measurement_arrives() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    let mut quota = json!({});
    for key in ["gemini-weekly", "3p-weekly", "gemini-5h", "3p-5h"] {
        quota[key] = json!({"remaining_fraction":0.01,"reset_time":"2020-01-01T00:00:00Z"});
    }
    s.capture(quota);
    let snapshot = fs::read_dir(s.cache())
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .unwrap();
    assert_eq!(
        fs::metadata(&snapshot).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let before = fs::read(&snapshot).unwrap();
    let usage = s.list();
    assert_eq!(usage.matches(" 0%").count(), 4);
    assert!(!usage.contains("reset") && !usage.contains("ahead of pace"));
    assert_eq!(
        s.run(&["--remaining", "--offline"], "")
            .matches("100%")
            .count(),
        4
    );
    assert_eq!(fs::read(&snapshot).unwrap(), before);
    s.capture(json!({"gemini-5h":{"remaining_fraction":0.375,"reset_in_seconds":1800}}));
    assert!(s.list().contains("62.5%"));
    assert!(s.run(&["--offline", "--remaining"], "").contains("37.5%"));
    let after = fs::read(&snapshot).unwrap();
    s.capture(json!({"gemini-5h":{"remaining_fraction":0.375,"reset_in_seconds":1800}}));
    assert_eq!(fs::read(&snapshot).unwrap(), after);
}

#[test]
fn mock_login_from_path_and_offline_mode() {
    let s = Sandbox::new();
    let other = s.home.join(".local/bin/agy");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "#!/bin/sh\necho 'Signed in as other@example.org'\n").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
    let mock = s.home.join("agy");
    fs::write(&mock,"#!/bin/sh\n[ \"$*\" = 'login --status' ] || exit 1\necho 'Signed in as alice@example.org'\n").unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
    let output = s
        .command(BIN)
        .env("PATH", &s.home)
        .arg("add")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(s.list().contains(EMAIL));
    // A keyring sign-in has no token file and is still cached.
    assert!(s.list().contains("[ACTIVE]"));
    let login = s
        .home
        .join(".gemini/antigravity-cli/antigravity-oauth-token-unified");
    fs::write(&login, "").unwrap();
    assert!(!s.list().contains("[ACTIVE]"));
    let output = s.command(BIN).env("PATH", &s.home).output().unwrap();
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("[ACTIVE]"));
    assert!(s.list().contains("[ACTIVE]"));
    fs::remove_file(login).unwrap();
    assert!(!s.list().contains("[ACTIVE]"));
    assert!(s.run(&["add"], "").contains("other@example.org"));
}

#[test]
fn purge_handles_a_damaged_registry_after_confirmation() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    s.capture(json!({"gemini-5h":{"remaining_fraction":0.25}}));
    fs::write(s.registry(), "[").unwrap();
    let active = s.cache().join("active.json");
    fs::write(&active, "{}").unwrap();
    s.run(&["purge"], "n\n");
    assert!(s.registry().exists() && active.exists());
    s.run(&["purge"], "y\n");
    assert!(!s.registry().exists() && !active.exists());
    assert_eq!(fs::read_dir(s.cache()).unwrap().count(), 1); // Shared lock
}

#[test]
fn new_registration_starts_fresh_even_if_the_old_cache_survived() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    let quota = json!({"gemini-5h":{"remaining_fraction":0.25}});
    s.capture(quota.clone());
    fs::remove_file(s.registry()).unwrap();
    s.run(&["add", EMAIL], "");
    assert!(s.list().contains("Waiting"));
    s.capture(quota);
    s.run(&["add", EMAIL], "");
    assert!(s.list().contains("75%"));
}

#[test]
fn restore_preserves_edits_to_other_status_line_options() {
    let s = Sandbox::new();
    for previous in [
        json!({}),
        json!({"statusLine":{"command":"cat","padding":2}}),
    ] {
        fs::write(&s.settings, previous.to_string()).unwrap();
        s.run(&["setup"], "");
        let mut updated = s.settings();
        updated["statusLine"]["padding"] = json!(1);
        updated["statusLine"]["enabled"] = json!(false);
        fs::write(&s.settings, updated.to_string()).unwrap();
        s.run(&["setup", "--remove"], "");
        let mut expected = previous;
        expected["statusLine"]["padding"] = json!(1);
        expected["statusLine"]["enabled"] = json!(false);
        assert_eq!(s.settings(), expected);
    }
}

#[test]
fn refuses_to_replace_a_symlink() {
    let s = Sandbox::new();
    let other = s.home.join("other.json");
    fs::write(&other, "{}").unwrap();
    symlink(&other, &s.settings).unwrap();
    assert!(!s
        .command(BIN)
        .arg("setup")
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(fs::read_to_string(&other).unwrap(), "{}");
}

#[test]
fn capture_tolerates_partial_events_and_preserves_original_input() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    s.capture(json!({"gemini-5h":{"remaining_fraction":0.25},"other":{"disabled":true,"remaining_amount":30}}));
    let before = s.list();
    assert!(before.contains("75%") && !before.contains("other"));
    for data in [
        "{bad json\n",
        "{}",
        r#"{"email":"alice@example.org","agent_state":"authenticating","quota":{"gemini-5h":{"remaining_fraction":0.5}}}"#,
    ] {
        assert_eq!(s.run(&["capture", "--passthrough"], data), data);
    }
    assert!(s.list().contains("75%"));
    s.capture(json!({"gemini-5h":{"remaining_amount":12}}));
    assert!(s.list().contains("12 units left"));
}

#[test]
fn concurrent_events_do_not_recreate_removed_accounts() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| s.capture(json!({"gemini-5h":{"remaining_fraction":0.2}})));
        }
        s.run(&["rm", EMAIL], "y\n");
    });
    assert!(s.list().contains("No accounts"));
    s.run(&["add", EMAIL], "");
    assert!(s.list().contains("Waiting"));
}

#[test]
fn narrow_terminal_and_weekly_pace() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    s.capture(json!({"gemini-weekly":{"remaining_fraction":0.05, "reset_in_seconds":345600}}));
    for width in ["42", "80", "120"] {
        let output = s
            .command(BIN)
            .arg("--offline")
            .env("COLUMNS", width)
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("95%") && text.contains("(ahead of pace)"));
        assert_eq!(text.contains('━'), width != "42");
    }
}

// Runs agyq on a real terminal and returns its output with the time of the first byte.
fn on_terminal(s: &Sandbox, rows: u16) -> (String, Duration, Duration) {
    let mut size = libc::winsize {
        ws_row: rows,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let (mut master, mut slave) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty fills both descriptors, which are owned right below.
    let (master, slave) = unsafe {
        assert_eq!(
            libc::openpty(
                &mut master,
                &mut slave,
                null,
                null.cast(),
                std::ptr::addr_of_mut!(size)
            ),
            0
        );
        (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    };
    let start = Instant::now();
    let mut child = s
        .command(BIN)
        .env("PATH", format!("{}:/usr/bin:/bin", s.home.display()))
        .env("TERM", "xterm")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(slave)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut master = fs::File::from(master);
    let (mut text, mut first) = (Vec::new(), None);
    let mut buffer = [0; 4096];
    // Linux reports an error instead of end of file once the child is gone.
    while let Ok(size @ 1..) = master.read(&mut buffer) {
        first.get_or_insert_with(|| start.elapsed());
        text.extend_from_slice(&buffer[..size]);
    }
    assert!(child.wait().unwrap().success());
    let text = String::from_utf8(text).unwrap();
    (text, first.unwrap(), start.elapsed())
}

fn mock_agy(s: &Sandbox, body: &str) {
    let mock = s.home.join("agy");
    fs::write(&mock, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn terminal_shows_quota_before_a_slow_sign_in_check() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    s.capture(json!({"gemini-5h":{"remaining_fraction":0.25}}));
    let slow = Duration::from_secs(1);

    mock_agy(&s, "sleep 1; exit 1");
    let (text, first, total) = on_terminal(&s, 40);
    assert!(first < slow && total >= slow);
    assert!(text.contains("75%") && !text.contains("ACTIVE") && !text.contains('\x1b'));

    mock_agy(&s, &format!("sleep 1; echo 'Signed in as {EMAIL}'"));
    let (text, first, total) = on_terminal(&s, 40);
    assert!(first < slow && total >= slow);
    // The title, account and one quota row are replaced in place.
    let (draft, rest) = text.split_once("\x1b[3A").unwrap();
    let (erase, full) = rest.split_once("\x1b[3A").unwrap();
    assert_eq!(erase, "\x1b[2K\r\n".repeat(3));
    assert!(draft.contains("75%") && !draft.contains("ACTIVE"));
    assert!(full.contains("75%") && full.contains("[ACTIVE]"));

    // The answer is cached, so the next run draws once.
    let (text, _, total) = on_terminal(&s, 40);
    assert!(total < slow && text.contains("[ACTIVE]") && !text.contains('\x1b'));

    // A list taller than the window cannot be redrawn and must not be repeated.
    fs::remove_file(s.cache().join("active.json")).unwrap();
    let (text, _, _) = on_terminal(&s, 3);
    assert_eq!(text.matches("75%").count(), 1);
    assert!(text.contains("[ACTIVE]") && !text.contains('\x1b'));
}

#[test]
fn an_event_from_another_account_only_asks_for_a_new_sign_in_check() {
    let s = Sandbox::new();
    mock_agy(&s, &format!("echo 'Signed in as {EMAIL}'"));
    let path = s.home.clone();
    let add = || s.command(BIN).env("PATH", &path).arg("add").output();
    assert!(add().unwrap().status.success());
    let quota = json!({"gemini-5h":{"remaining_fraction":0.25}});
    s.capture(quota.clone());
    assert!(s.list().contains("[ACTIVE]"));
    let event = json!({"email":"bob@example.org","quota":quota}).to_string();
    s.run(&["capture"], &event);
    assert!(!s.list().contains("ACTIVE") && !s.list().contains("bob"));
}

#[test]
fn setup_keeps_the_order_of_existing_settings() {
    let s = Sandbox::new();
    let original = r#"{
  "zeta": 1,
  "statusLine": {
    "type": "command",
    "padding": 2,
    "command": "cat"
  },
  "alpha": {
    "b": 1,
    "a": 2
  }
}
"#;
    fs::write(&s.settings, original).unwrap();
    s.run(&["setup"], "");
    let installed = fs::read_to_string(&s.settings).unwrap();
    let changed = original
        .lines()
        .zip(installed.lines())
        .filter(|(a, b)| a != b);
    assert_eq!(changed.count(), 1);
    s.run(&["setup", "--remove"], "");
    assert_eq!(fs::read_to_string(&s.settings).unwrap(), original);
}

#[test]
fn large_balances_stay_readable() {
    let s = Sandbox::new();
    s.run(&["add", EMAIL], "");
    s.capture(json!({"credits":{"remaining_amount":1234567},"other":{"remaining_amount":2.504}}));
    let text = s.list();
    assert!(text.contains("1234567 units left"), "{text}");
    assert!(text.contains("2.5 units left"));
}
