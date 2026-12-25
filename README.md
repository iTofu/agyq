# agyq

See the last known quotas for your Antigravity CLI accounts in one terminal view. Compare five-hour and weekly usage, check reset times and see which account is signed in.

English | [中文](README.zh-CN.md)

![agyq showing usage, reset times and a weekly pace warning for three example accounts](docs/demo/agyq.png)

## Quick start

On macOS or Linux, sign in to Antigravity CLI (`agy`), then run:

```sh
brew install iTofu/tap/agyq
agyq setup
agyq add
```

Open a new `agy` session and use it as usual. Once AGY sends a [status line event](https://antigravity.google/docs/cli/statusline/) with your email and quota, run `agyq` in another terminal. Repeat `agyq add` after signing in to each additional account. You only need to run setup once.

To build from a checkout with Rust 1.80 or later, run `cargo install --locked --path .` in the repository root. Put Cargo’s bin directory on your `PATH`, then follow the same setup steps.

## Commands

| Command | Action |
| --- | --- |
| `agyq` or `agyq list` | Show usage for registered accounts |
| `agyq --remaining` | Show remaining quota instead |
| `agyq --offline` | Skip the sign-in check. Can be combined with `--remaining` |
| `agyq add` | Register the account reported by `agy login --status` |
| `agyq add alex@example.com` | Register an email offline. Capture starts with the next matching event |
| `agyq rm 1` or `agyq rm alex@example.com` | Confirm removal of one account and its snapshot. Numbers close up automatically |
| `agyq purge` | Confirm removal of all registered accounts, quota snapshots and cached sign-in status, even if the account list is damaged |
| `agyq setup --dry-run` | Preview the status line integration |
| `agyq setup --remove` | Restore the previous status line. Also accepts `--dry-run` |

## Reading the display

- **ACTIVE** identifies the account reported by AGY. Quotas appear immediately. When the sign-in needs checking, the mark is added once AGY answers, usually within a few seconds. The result is cached for up to five minutes. Signing in and switching accounts are handled by AGY.
- **updated** is the timestamp of the saved local reading. Listing accounts reads snapshots. An inactive account can remain out of date until you use it again on this machine.
- **After a reset**, the Gemini and Claude/GPT percentage bars assume 0% used (100% remaining) until the next reading. This local estimate works best on a single device. Activity elsewhere can make it inaccurate. The original snapshot and timestamp are preserved.
- **ahead of pace** appears after the first 24 hours of a weekly window when usage at capture exceeds the elapsed share of the week by at least 15 percentage points.
- **Waiting** means there is no snapshot yet. Check that the registered address matches AGY, the status line is enabled and your CLI supplies `email` and `quota`.

## Integration and privacy

`agyq setup` updates `~/.gemini/antigravity-cli/settings.json` and writes a private `agyq-statusline.sh` beside it. The wrapper passes the original input to an existing command and preserves its output. With no custom command, it requests the built-in display alongside capture. Setup can be repeated after moving the binary. It stops on conflicting edits, symlinks or a disabled status line.

If you already send the event to `agyq capture` in your own status line, skip setup. Capture accepts JSON on stdin and runs only when AGY invokes it. There is no daemon or quota polling. Only registered addresses are recorded. The collector saves the email, optional plan, quota readings, reset times and capture time. Your previous status line command stays in the local wrapper for restoration. Removal preserves later changes to padding and visibility. If you replaced the command itself, agyq stops before overwriting it.

| Platform | Account list | Snapshots and sign-in cache |
| --- | --- | --- |
| macOS | `~/Library/Application Support/agyq/` | `~/Library/Caches/agyq/` |
| Linux | `$XDG_DATA_HOME/agyq/` (default `~/.local/share/agyq/`) | `$XDG_CACHE_HOME/agyq/` (default `~/.cache/agyq/`) |

These files contain personal information in plaintext. Redact addresses before sharing screenshots. The login check reads file metadata for cache invalidation and delegates identity lookup to `agy login --status`. It looks for `agy` in absolute directories on `PATH`, then falls back to `~/.local/bin/agy`. Use `--offline` to rely on cached identity only.

## Upgrade or remove

```sh
brew upgrade agyq
agyq setup
```

To uninstall, optionally run `agyq purge` first if you want to delete your local data. Then run:

```sh
agyq setup --remove
brew uninstall agyq
```

For a Cargo install, use `cargo uninstall agyq` in the last step.

## Acknowledgments

agyq is an independent project. The layout of its multi-account quota view was inspired by `cswap list` from [claude-swap](https://github.com/realiti4/claude-swap).

[Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE)
