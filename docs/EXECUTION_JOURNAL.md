# Moonbyte engineering execution journal

This file records verified engineering work on the existing Moonbyte pull request. It is not a feature roadmap or a claim of release readiness.

## 2026-12-02 — Session leave and account-deletion ordering

- Reverified PR #3 is open and unmerged on `feat/player-foundation-privacy-ecosystem`, targeting `main`, at source head `232902d3c6b5f2c46712e228215521ac4ef4a7c3`.
- Re-read the repository instructions, current implementation map, architecture, command reference, game catalogue, fairness/privacy/operations contracts, accepted ADRs 0001–0013 and the relevant World Loom integration contract. The tracked tree has only the root `AGENTS.md`; no nested instructions, `GAME_RUNTIME.md` or `ECONOMY_AND_VAULTS.md` file exists on this head.
- Found that `GameRuntime::leave` locked the session row without first acquiring the canonical per-player advisory lock. Account deletion uses player → session ordering. The old leave path did not recreate deleted data, but it bypassed the documented serialization contract and could complete while deletion was queued.
- Changed leave to acquire `database::lock_existing_player` before locking the session row. A stale leave after deletion now returns the typed `PlayerNotReady` result instead of mutating a removed session.
- Added a PostgreSQL regression that queues deletion first and leave second behind the same advisory lock, then verifies deletion wins and the stale leave is rejected. Updated the Architecture and Implementation Map contracts.
- Current-head CI on the pre-change head passed: run [46622397136](https://github.com/VireonNoctis/Moonbyte/actions/runs/46622397136) — repository validation, validator tests, shell checks, Rust formatting, PostgreSQL-backed workspace tests, backup/restore round-trip and Clippy. The new commit still requires its own Actions verification; no local Cargo/PostgreSQL test run is claimed.
- No migration, dependency, language, database, Discord command surface or web client was introduced.

**Next:** verify the new deletion/leave race test on current-head CI; continue auditing session recovery, privacy export/deletion and cross-domain idempotency.


## Verification update — 2026-12-02

- Implementation commit: `d44e1736c80cd46d39e7375d31b594be1140c425`; unused-import cleanup: `d25edbeee465f2088af81f83ecfff4e4bffac1a6` (current head).
- Current-head CI runs [46848351754](https://github.com/VireonNoctis/Moonbyte/actions/runs/46848351754) and [46848342037](https://github.com/VireonNoctis/Moonbyte/actions/runs/46848342037) both completed successfully on `d25edbeee465f2088af81f83ecfff4e4bffac1a6`.
- Verified job steps include repository configuration validation, validator helper tests, operational shell checks, Rust formatting, PostgreSQL-backed workspace tests, backup/restore round-trip and Clippy with warnings denied.
- No local Cargo or PostgreSQL test run is claimed.


## 2026-12-02 — UTC-stable Wayfarer day boundaries

- The product's daily calendar is intended to be stable, but the Wayfarer quest board, rotation rows, progress filters and journey-day inserts used PostgreSQL `CURRENT_DATE`. That value follows the connection's session timezone, so deployments with a non-UTC PostgreSQL timezone could show a different daily board or split progress at a different boundary from the documented UTC calendar.
- Changed daily quest rotation, board reads, acceptance, progress and journey-day writes to use the UTC date explicitly. The rotation computes one UTC date inside its transaction and binds that same date to the seed and quest rows.
- Added a PostgreSQL regression that sets the transaction session timezone to a deliberately different calendar date, then verifies rotation rows, active objective progress and journey-day records all remain on the UTC date.
- Updated the Implementation Map and Fairness contract. No migration, reward, objective definition, database, Discord surface or economy rule changed.
- Verification: exact-head CI run [46852046163](https://github.com/VireonNoctis/Moonbyte/actions/runs/46852046163) completed successfully. Repository configuration validation, validator helper tests, operational shell checks, `cargo fmt --all -- --check`, `cargo test --workspace --locked` (125 passed, including `daily_quest_and_journey_dates_are_utc_not_session_local`), PostgreSQL backup/restore round-trip, and `cargo clippy --workspace --all-targets --locked -- -D warnings` all passed. No local Cargo/PostgreSQL run is claimed.


- CI follow-up: GitHub Actions run [46851787081](https://github.com/VireonNoctis/Moonbyte/actions/runs/46851787081) stopped at `cargo fmt --all -- --check`; the only reported issue was formatting in the new regression test. Corrected the exact rustfmt diff without changing behavior. A fresh current-head run is required for PostgreSQL tests and Clippy.

## 2026-12-04 — Valid Discord snowflake in Expedition deletion-race fixture

- Rechecked the named regression `checkpoint_advancement_waits_for_member_deletion_before_writing_progress`. Its synthetic player ID was Unix nanoseconds since epoch: numeric and within the current database constraint, but not a Discord snowflake.
- Replaced it with a timestamp-derived Discord snowflake: milliseconds since the Discord epoch occupy the high timestamp bits and the nanosecond remainder supplies a bounded 22-bit sequence. This preserves uniqueness for the test while exercising the same identifier shape as production Discord IDs. No production validation or database constraint was weakened.
- Commit: `edf8efddc039d203c4612f3c3ce2281163d55865`.
- Verification: committed to the existing PR branch. Exact-head CI was triggered by the push and must be inspected before marking the regression VERIFIED. No local Cargo/PostgreSQL test run is claimed.
- Next: inspect exact-head CI, then continue account deletion/export and domain-event idempotency audits.


- CI correction: the first PR run [47297031833](https://github.com/VireonNoctis/Moonbyte/actions/runs/47297031833) reached `cargo fmt --all -- --check` and failed only on one rustfmt line-wrap in the new fixture; PostgreSQL tests, backup/restore and Clippy were skipped by the workflow after that failure. Applied the exact formatter diff in `3910bb7fed3cad3e5a2f3cc7e47a7e198134e803`. A new current-head run is required; the earlier failure is not counted as a pass.



## 2026-12-05 — Current-head CI and Expedition deletion-race recheck

- Reverified PR #3 remains open and unmerged on `feat/player-foundation-privacy-ecosystem`, targeting `main`, at head `ddf62a981bf1271ddd52c72625a735ad2fad45b0` before this audit.
- Exact-head GitHub Actions run [47297241656](https://github.com/VireonNoctis/Moonbyte/actions/runs/47297241656) completed successfully. Its repository-validation job passed configuration validation, validator helper tests, shell-script checks, Rust formatting, PostgreSQL-backed workspace tests, backup/restore round-trip and Clippy.
- Re-read `checkpoint_advancement_waits_for_member_deletion_before_writing_progress`. The fixture now derives a numeric Discord snowflake from milliseconds since the Discord epoch and a bounded 22-bit sequence; production identifier constraints remain unchanged. The passing exact-head workspace test step includes this regression.
- No Moonbyte source changes were made in this audit run; no local Cargo/PostgreSQL test is claimed. Continue with the remaining cross-domain idempotency, privacy and live Discord acceptance gates.
