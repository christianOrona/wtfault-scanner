# Icon, Ask your mechanic, Garage, dashboard layouts and Android Auto — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship the five pieces in the spec on one branch, installable on the owner's Pixel.

**Architecture:** Storage in `core/session` (one new migration), thin axum routes in
`apps/api`, React screens in `apps/desktop/src`, and a Car App Library service in the
checked-in Android project that talks to the core over loopback.

**Tech Stack:** Rust (rusqlite, axum), React 18 + TypeScript, Kotlin + androidx.car.app.

**Spec:** `docs/superpowers/specs/2026-12-15-car-features-design.md`

## Global Constraints

- Run `scripts/check.ps1`, not `cargo test --workspace` (the desktop shell is its own workspace).
- `core/session` has `#![warn(missing_docs)]`: every pub item and every pub struct field gets a `///` line.
- Comments explain why, in the repo's plain-English voice. User-facing copy is short and plain.
- Commits authored as the repo's configured user, no AI trailer.
- Loopback API: Kotlin sends no `Origin` header and `Host: 127.0.0.1:8787`.

## Review Focus

1. Merging a no-VIN car into itself, or into a car that does not exist → refused with a clear error, nothing changed.
2. A dashboard layout naming a signal this car does not have → tile skipped, not an error.
3. Ask your mechanic with a code that has no description and no place → prompt still reads well.
4. Car screen opened with the phone app closed or the adapter disconnected → a message, never a crash.
5. A car with sessions but no VIN and no nickname → Garage card still identifies it (date first seen).

---

### Task 1: Icon
**Files:** create `apps/desktop/src-tauri/icons/source.svg`; regenerate `apps/desktop/src-tauri/icons/**`;
copy Android mipmaps into `apps/desktop/src-tauri/gen/android/app/src/main/res/`; replace `apps/desktop/src/assets/icon.png`;
set `ic_launcher_background` to the navy.
- [ ] Draw the SVG (1024×1024, mark inside the central 66%), render to PNG, `npx tauri icon`.
- [ ] Check the 48 px render by eye; commit.

### Task 2: Storage — migration 7, garage and dashboard layouts (`core/session`)
**Files:** modify `core/session/src/schema.rs`, `core/session/src/store.rs`; test inline.
**Produces:**
- Migration 7: `ALTER TABLE vehicles ADD COLUMN nickname TEXT;` and
  `CREATE TABLE dashboard_layouts (vehicle_key TEXT PRIMARY KEY, tiles TEXT NOT NULL, updated_at TEXT NOT NULL);`
- `pub struct GarageEntry { vehicle: Vehicle, nickname: Option<String>, first_seen: String, last_seen: String, session_count: i64, latest_codes: Vec<String>, finding_count: i64 }`
- `Store::garage(&self) -> AimResult<Vec<GarageEntry>>` — vehicles with ≥1 session, last visit first; `latest_codes` = distinct codes from that vehicle's newest session that has any.
- `Store::set_nickname(&self, id: &VehicleId, nickname: Option<&str>) -> AimResult<()>` — trimmed, empty = NULL, not_found if no row.
- `Store::merge_vehicle(&self, from: &VehicleId, into: &VehicleId) -> AimResult<()>` — refuses `from == into`, refuses a `from` that has a VIN, not_found for either missing; moves sessions, deletes `from`, one transaction.
- `Store::dashboard_layout(&self, key: &str) -> AimResult<Option<String>>` / `Store::set_dashboard_layout(&self, key: &str, tiles_json: &str) -> AimResult<()>`.
- [ ] Tests: garage ordering and counts; nickname round trip and blank clears; merge moves sessions and deletes the row; merge refusals (same, has VIN, missing); layout upsert replaces.
- [ ] `cargo test -p aim-session`, clippy `-D warnings`; commit.

### Task 3: Routes (`apps/api`)
**Files:** modify `apps/api/src/routes.rs`, `apps/api/tests/end_to_end.rs`, `docs/API.md`.
**Consumes:** Task 2. **Produces:** `GET /api/v1/garage` → `GarageEntry[]` plus `current_vehicle_id`;
`PATCH /api/v1/garage/{id}` `{nickname}`; `POST /api/v1/garage/{id}/merge` `{into}`;
`GET /api/v1/dashboard?vin=` → `{vehicle_key, tiles}` (`tiles` = `[]` when none);
`PUT /api/v1/dashboard` `{vin, tiles}`. Key = upper-case VIN or `"default"`. Tiles are validated as a JSON array of ≤ 24 objects each with a string `signal`.
- [ ] End-to-end test for each route against the simulator; commit.

### Task 4: Ask your mechanic (desktop UI)
**Files:** create `apps/desktop/src/components/mechanicPrompt.ts`; modify `CodesPane.tsx`, `AskPane.tsx`, `App.tsx`.
**Produces:** `mechanicPrompt(dtcs: Dtc[], opts: { vehicle?: string | null; frame?: FreezeFrameData | null }) => string`;
CodesPane prop `onAskMechanic?: (prompt: string) => void`; AskPane prop `seed?: { id: number; text: string } | null` (sends once per id).
- [ ] Button on each card/row and one under the list; `npm run build`; commit.

### Task 5: Garage (desktop UI)
**Files:** create `apps/desktop/src/components/GaragePane.tsx`; modify `tabs.ts` (new tab `garage`, first in `MORE_TABS`, not in `NEEDS_CAR`), `App.tsx`, `api/client.ts`, `api/types.ts`, `styles.css`.
- [ ] Cards, rename, "Name it" / "It's my …" for no-VIN cars; `npm run build`; commit.

### Task 6: Dashboard layouts (desktop UI)
**Files:** create `apps/desktop/src/components/DashboardEditor.tsx`; modify `LivePane.tsx`, `api/client.ts`, `api/types.ts`, `styles.css`.
**Produces:** `interface DashTile { signal: string; style: "number" | "bar" | "spark"; size: "normal" | "wide"; low?: number | null; high?: number | null; car: boolean }`.
- [ ] Load layout for the VIN on start; edit mode (up/down, style, size, limits, On car screen); save; tiles past a limit marked; `npm run build`; commit.

### Task 7: Android Auto
**Files:** create `gen/android/app/src/main/java/com/wtfault/scanner/car/{CarService.kt, CoreClient.kt, HomeScreen.kt, DashboardScreen.kt, CodesScreen.kt}`, `res/xml/automotive_app_desc.xml`; modify `AndroidManifest.xml`, `app/build.gradle.kts`.
- [ ] `CoreClient` (HttpURLConnection + org.json): `adapter()`, `dashboard(vin)`, `read(module, signals)`, `codes(module)`.
- [ ] Screens per spec; Gradle build; commit.

### Task 8: Ship to the phone
- [ ] `scripts/check.ps1`; `scripts/build-android.ps1` (debug); install on the Pixel; screenshots; docs (`docs/ANDROID.md` Android Auto section, CHANGELOG).
