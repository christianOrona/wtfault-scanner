# Device sync: build plan

**Spec:** `docs/superpowers/specs/2026-12-23-device-sync-design.md`

**Goal:** sync two installs through Google Drive and merge what they know
without losing a fact.

- [ ] **1. Ledger** (`core/session`): schema 9, `ledger.rs` (facts, sightings,
  decisions, the pure `resolve`), import carries them, renames, car merges and
  removals. Tests: convergence in either order, re-import adds nothing, a hidden
  fact stays hidden, a renamed or merged car stays so.
- [ ] **2. Safety** (`core/diagnostics`): the write gate reads this device's own
  newest measurement. Tests: a synced "open" does not open; a newer "closed"
  closes.
- [ ] **3. Reconciler** (`core/agent/reconcile.rs`): prompt, parse, validate.
  Tests: each rule in the spec has a rejected answer; a VIN in a claim is
  withheld.
- [ ] **4. Sync engine** (`core/sync`): `Remote` trait, Google Drive, device
  sign-in, `sync_once`. Tests against a fake Google and an in-memory remote.
- [ ] **5. API** (`apps/api`): `/sync/*`, `/knowledge/*`, the background loop.
- [ ] **6. Screens**: Settings > Sync, conflicts, history and undo on the
  knowledge panel, following `docs/PHONE-UI.md`.
- [ ] **7. Android**: metered-connection check.
- [ ] **8. Docs**: SYNC.md (with the Google steps), CODE_SIGNING, SECURITY,
  README, API, CHANGELOG, release workflow variables.
- [ ] **9. Checks**: `scripts/check.ps1`, two real instances syncing through a
  fake Google, phone-width screenshots.

## Review focus

- Two devices syncing for the first time at the same moment.
- A sync cut off half way: the next one finishes it, and nothing is half applied.
- A newer app's file reaching an older app: skipped with a plain message.
- A damaged or foreign file in the folder: skipped, named, and the rest goes on.
- Access removed at Google's end: says to connect again, and does not retry
  for ever.
