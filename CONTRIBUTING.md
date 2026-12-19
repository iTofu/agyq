# Contributing to agyq

Build with Rust 1.80 or later on macOS or Linux. Keep the lockfile in sync and run `make check` before submitting a change. This runs formatting, Clippy and the CLI tests. `make build` produces `target/release/agyq`.

Use temporary homes and synthetic events for tests. The integration suite covers the real executable, including the generated status line wrapper and a mock `agy`. For changes to capture or setup, check that the original renderer still receives the same bytes, repeated setup is safe and removal restores the original command.

On macOS, `make demo` uses Swift and AppKit to render the release binary's terminal output with three simulated accounts. Inspect `docs/demo/agyq.png` before committing a UI change. The runtime is Rust only.

When reporting a problem include the agyq and AGY versions, OS, terminal width and a minimal reproduction. Replace real emails and paths with examples. Keep raw status line events, account files and login material private.
