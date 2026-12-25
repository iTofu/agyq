# Changelog

## 0.1.2 · 2026-12-25

- Show quotas immediately in a terminal. The ACTIVE mark is added in place once AGY confirms the sign-in, instead of holding back the whole list for seconds.
- Cache the sign-in when AGY keeps it in the system keyring without a token file. Previously every run asked AGY again.
- Check the sign-in again after an event from another account, so ACTIVE follows an account switch sooner.
- Keep the ACTIVE mark when AGY refreshes its token during the check, and allow for a slow system keyring.
- Preserve the key order of AGY's `settings.json` during setup and removal.
- Show large unit balances in full instead of scientific notation.
- Remove the undocumented `open` and `_capture` commands left over from the prototype.

## 0.1.1 · 2026-12-20

- Keep fresh quota readings when two reset times are seconds apart but fall on opposite sides of a reset.
- Start a new registration with a clean snapshot even if an older cache survived.
- Allow confirmed `agyq purge` to clear a damaged account list. Concurrent changes still cancel removal.
- Restore the original status line command while preserving later padding and visibility edits.
- Resolve `agy` from absolute directories on `PATH` first, with `~/.local/bin/agy` as a fallback.

## 0.1.0 · 2026-12-20

First public release for macOS and Linux.

- Compare five-hour and weekly quota snapshots for multiple Antigravity CLI accounts.
- See the signed-in account, plan, reset countdowns and weekly pace at a glance.
- Switch between used and remaining percentages or view snapshots offline.
- Register and remove accounts locally. Capture runs through AGY's status line.
- Preview setup, keep an existing renderer and restore it on removal.

After a known percentage window expires, agyq assumes zero usage locally until the next AGY reading. The original snapshot retains its timestamp.
