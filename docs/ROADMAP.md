# Moonbyte Roadmap

> Document version 1.0.0. All completed checkboxes below mean implemented in source and CI-tested where noted; they do not mean a Discord bot has been registered, invited or deployed.

## Source foundations implemented to date

- [x] Rust/Tokio/Serenity/Poise application, validated environment configuration and PostgreSQL/SQLx persistence.
- [x] Ordered migrations, durable JSONB game sessions, row-locked mutations, restart recovery, 24-hour inactive-session retention and a serialized 10-session per-player/per-scope active cap.
- [x] Shared prefix/slash command handlers, configurable guild prefixes and optional command-channel restriction.
- [x] Reusable Discord title-panel presentation with optional slash `title` fields and prefix title text across Craft, Tavern, Games, player overviews, inventory/collection, Atlas/Chronicle, Quests and active-session views; Expedition catalogue/status views reuse the standard panel and board embeds retain canonical game titles.
- [x] Slash autocomplete dropdowns for recipes, games, Atlas locations, finite Quest/Rivalry/Expedition actions and profile visibility; recipe labels show their output and ingredients while values remain canonical IDs.
- [x] Conservative typo suggestions for recipes, game IDs, Atlas destinations and finite action verbs; suggested values are never auto-executed.
- [x] Graceful Ctrl-C and Unix SIGTERM shutdown with minimised structured tracing.
- [x] Four playable games and guild-scoped multiplayer lobbies.
- [x] Numbered Discord board controls for Tic-tac-toe, Connect Four and Memory Match, routed through the authoritative GameRuntime.
- [x] Player profiles/preferences, versioned policy consent, private data inventory, version 12 export and confirmed deletion; export uses a repeatable-read snapshot and deletion-race coverage is deterministic. Atlas, direct Wayfarer and Expedition start/join writes serialize against account deletion and re-check profile existence.
- [x] Completed results, aggregate statistics, five achievements and the earned-only Moonbits ledger.
- [x] Seventeen Tavern destinations, including the Satchel, Postcard Wall and Workshop.
- [x] Five-location Atlas, direct-neighbour travel, private Chronicle pages and five account-bound postcards.
- [x] Two fixed materials earned through authored Atlas discoveries, with migration backfill.
- [x] One deterministic crafting recipe with atomic input consumption, account-bound output provenance and repeat-craft protection.
- [x] Optional Wayfarer objectives, cumulative journey days, cosmetic companion milestones and mutually accepted private rivalries; seven stable daily objectives now include first-time crafting and completed Expeditions, committed atomically with their source actions.
- [x] Derived per-game and overall Mastery ranks calculated from existing statistics; added `.mastery [game]` and the private Player Card projection without adding a data table.
- [x] Dedicated `.streak` / `.streak milestones` views backed by the canonical companion milestone catalogue, and a private Chronicle Rivalry Log for mutually accepted head-to-head records.
- [x] Lantern Road Expedition v1 with solo/group state, explicit opt-in, persistent checkpoints, pause/resume/leave and privacy coverage.
- [x] Versioned Expedition route catalogue with the second authored Glasswater Crossing route, reciprocal Atlas-edge tests, route-specific clue validation, PostgreSQL migration 0018, and export/deletion-backed integration coverage.
- [x] Manual PostgreSQL backup and guarded empty-database restore scripts, plus a database readiness check in the ping command.
- [x] Initial privacy policy baseline v1.0.0, superseded by v1.0.1 channel-visibility clarification; product blueprint labels.
- [x] Mosslight Resonance solo Puzzle Vault: three authored chambers, explicit private entry, PostgreSQL save stones, resume/pause/leave, fixed one-time keepsake, Chronicle/Wayfarer hand-off, export/deletion and concurrency/replay coverage. CI passed 96 PostgreSQL-backed tests, rustfmt, the PostgreSQL backup/restore round-trip and Clippy; private development-guild interaction verification remains a deployment gate.
- [x] Private Player Card v1: private cross-system projection from the owning game, achievement, Wayfarer, Rivalry, Chronicle, inventory and Vault stores, with command shortcuts. The read-only panel renderer and source build are CI-tested; public/guild profile projections remain deferred.
- [x] First opt-in Guild Project: a server-scoped Lantern Road Survey with manager-authorised setup, explicit join/leave, private aggregate status, idempotent shared-Expedition contributions, anonymous progress, membership export/deletion and actual-uninstall cleanup.
- [x] Seasonal Almanac v1: four published annual UTC chapter windows and a private archive projection over Atlas, Workshop, Vault and completed Expedition evidence; all source routes remain evergreen and no duplicate seasonal reward state is stored.

## Remaining before a first Discord bot deployment

1. **Register and configure the Discord application**
   - Create the Discord application and bot identity; provision its token through a secret manager.
   - Enable only required intents and configure a least-privilege invite for a private development guild.
   - Verify global slash-command registration, prefix behavior, buttons, permissions, guild settings and bot uninstall cleanup in Discord.

2. **Prepare production operations**
   - Provision PostgreSQL with TLS, restricted network access, a dedicated role and documented ownership.
   - Schedule encrypted off-host backups, define retention and recovery objectives, and alert on backup failures.
   - Rehearse restoration into a new empty database; document the measured recovery point and duration.
   - Configure process supervision, log retention, uptime monitoring and an incident contact.

3. **Finish interaction and reliability verification**
   - Add development-guild smoke tests for stale buttons, simultaneous clicks, deleted messages and terminal boards.
   - Add durable interaction receipts only if test/deployment evidence shows the current row-locked action-version guard is insufficient.
   - Review component accessibility and rate-limit/partial-delivery behavior.

4. **Expand the connected game world**
   - Add more authored materials and deterministic recipes only after the first Workshop recipe is fully verified.
   - Add further authored Puzzle Vault blueprints only after Mosslight Resonance has passed its privacy, concurrency, replay and recovery gates. The first implementation is tracked against [ADR 0013](DECISIONS/0013-first-puzzle-vault-vertical-slice.md).
   - Add a further authored Expedition route, story quests and reviewed original word/puzzle packs. Lantern Road and Glasswater Crossing now share the versioned route service; the Lantern Road Survey remains exclusive to its original route.
   - Expand the first Guild Project into reviewed shared collections and milestone hand-offs only after moderation, visibility, reward settlement and abuse boundaries are tested.

## Later proposals

- Fixed-price Bazaar listings and work orders after ownership, moderation, duplicate protection and atomic settlement are complete.
- Festivals with authored seasonal quest/art/story content, additional companion cosmetics and homesteads after their owning systems exist. The private Player Card remains a read-only projection; public and guild-facing cards remain deferred.
- Public player directory and leaderboards only with explicit visibility controls and privacy-complete projections.
- Broader social surfaces only after guild isolation, consent and deletion boundaries are complete. The first Guild Project does not expose member lists or public player profiles.

## Release gates

A feature is complete only when its owning Rust module controls state transitions; migrations are ordered; actions are validated and idempotent; concurrency and recovery are tested; Discord UX has accessible labels and text fallback; privacy inventory/export/deletion is complete; and all canonical docs agree with code.

A source implementation is not a release. The project becomes launch-ready only after the Discord application, deployment secrets, PostgreSQL operations, recovery process and live Discord acceptance checks are configured.


## Engineering execution journal

### 2026-11-29 — Day 1 audit

- Verified the existing pull requests remain open and target `main`: Driftglass #50 is on `test/macos-event-output-cleanup-2026-11-28` at `d7eefcfbd6e3a6fc42972b0073a7b27731f48e5d`; Moonbyte #3 is on `feat/player-foundation-privacy-ecosystem` at `a169fc491a602ad5beeb7c0403ab549180fd1049`. No PR was merged and no branch/history was rewritten.
- Re-read the central engineering instructions and both repository-level `AGENTS.md` files. Inspected Moonbyte's current README, Final Vision, Implementation Map, Architecture, Commands, Game Catalogue, Fairness, Privacy, Operations, Roadmap, Atlas index and Wayfarer integration contract. The former `docs/GAME_RUNTIME.md` and `docs/ECONOMY_AND_VAULTS.md` are deleted on this PR branch; the live runtime and economy boundaries are now described in the Implementation Map, Architecture and Fairness documents.
- Audited the account-deletion boundary across profile creation, consent acceptance, game sessions, Atlas, inventory, Expeditions and Guild Project membership. Guild Project membership has a cascading profile foreign key; no production constraint was weakened.
- Fixed a user-visible formatting defect in `src/commands.rs`: privacy inventory and deletion receipts emitted literal `\\n` text around Guild Project membership and Expedition actor-link counts. Consolidated related counts through a newline-joining helper and added `privacy_record_counts_render_as_separate_lines`.
- Commit: `a169fc491a602ad5beeb7c0403ab549180fd1049` — `fix(commands): render privacy record counts on separate lines`.
- Verification: the new source was fetched back from the PR branch and checked for the old literal separators and the new regression test. No Actions run/status was attached to this exact head at the time of inspection. The last inspected passing repository-validation workflow (`46184070694`) was on the prior Moonbyte head; it does not verify this commit. No local Cargo/PostgreSQL environment is exposed through the repository connector.
- Driftglass #50 remains a focused macOS observer output-safety fix. Its current head has no attached CI run/status; the earlier workflow results inspected during the initial audit were on an older SHA and do not verify `d7eefcf`.

**Next:** verify CI on the updated Moonbyte head; continue the full command/session/transaction audit, and inspect Driftglass capture, schema, comparison and report workflows beyond the current macOS fix.


### 2026-11-29 — Day 1 follow-up

- Fixed the current-head `cargo fmt --check` failure in `src/commands.rs` with rustfmt-equivalent formatting only. Commit: `c1af6a3f92611212e56aef2f541b063bf8d5ca22`.
- Current-head CI [run 46247996976](https://github.com/VireonNoctis/Moonbyte/actions/runs/46247996976) passed: repository validation, Python validator tests, Rust formatting, **116 PostgreSQL-backed tests**, backup/restore round-trip, and Clippy with warnings denied.
- Rechecked the historical literal-\\n documentation finding. The affected current files no longer contain malformed literal sequences; the remaining escaped sequence in this roadmap is explanatory prose about the old defect.
- Confirmed the source Tavern catalogue contains 17 destinations and corrected the PR description to match.
- Updated the PR verification section to identify the passing current-head workflow and preserve the pre-launch limitations.
- Current verified source head: `c1af6a3f92611212e56aef2f541b063bf8d5ca22`. Discord registration, live gateway tests, production PostgreSQL provisioning, encrypted off-host backups and production monitoring remain external gates.

**Next:** continue the independent audit of every player-owned writer, deletion/export coverage, guild isolation, game runtime recovery and cross-system idempotency.


### 2026-12-01 — Account-owned mutation serialization

- Re-audited player-owned write paths against the account-deletion transaction. Guild Project enrolment could pass command consent/profile preflight, then wait until after deletion had removed personal membership; the service did not share the deletion lock. Workshop crafting used a separate inventory-only advisory key and could also proceed after a stale preflight.
- Added the canonical database::lock_player transaction helper and migrated profile creation/deletion, consent acceptance, game sessions, Expeditions, Vault, Guild Project membership and Workshop crafting to the same per-player lock. Crafting retains its narrower inventory lock after the account lock.
- Guild Project join now checks that the profile still exists after acquiring the lock. Added a deterministic deletion-first race regression proving stale enrolment cannot recreate membership.
- Workshop crafting now checks profile ownership after acquiring the same lock and returns a distinct unavailable-profile outcome. Added a deterministic deletion-first race proving stale crafting cannot recreate inventory; command feedback directs the player back through current consent.
- Commits: 3408d041cbd29217d6edf721a76e139bbc990497 (Guild Project deletion race), 776e7b1f77130719aba31cbe61dd77a4a3596db0 (shared lock contract and crafting race), 7f6c951d1525bc836ee30ae25f1fa566d56b5546 (rustfmt correction).
- Verification: GitHub Actions run 46612771498 passed on source head 7f6c951d1525bc836ee30ae25f1fa566d56b5546: repository validation, Python validator tests, rustfmt, 118 PostgreSQL-backed Rust tests, PostgreSQL backup/restore round-trip and Clippy with warnings denied. The immediately preceding run failed only on rustfmt; the exact formatting diff was corrected before the passing run.
- External gates remain unchanged: Discord application registration/invite, live development-guild interaction tests, production PostgreSQL provisioning/TLS, encrypted off-host backups, monitoring and recovery rehearsal.

- Completed the remaining Atlas and direct Wayfarer writer audit: Atlas initialization/travel and daily quest/rivalry mutations now acquire the canonical account lock and re-check profile existence; rivalry actions lock both participants in stable order. Added deletion-first PostgreSQL race tests for Atlas initialization/travel, quest board/accept/claim and rivalry invite/accept/decline.
- Profile identity and preference updates now share the same deletion lock and reject stale edits through the current-consent path. Reused the common advisory-lock waiter test helper and added a profile-edit deletion race test.

**Next:** verify the new current-head PostgreSQL race tests and full CI; continue independent privacy/export and Discord interaction review.


### 2026-12-01 — Expedition start/join deletion boundary

- Rechecked the account-deletion race in Expedition checkpoint advancement. The regression fixture uses a numeric snowflake-shaped player ID; the existing test still asserts that queued checkpoint advancement re-reads the run after deletion and cannot restore player-owned progression.
- Found that Expedition start and join took the canonical player advisory lock but relied on the Atlas starting-location row to imply profile existence. After a stale command waited behind account deletion, this produced a misleading `NotAtStart` response rather than an explicit unavailable-player result.
- Added a typed `PlayerUnavailable` outcome and made start/join call the shared lock-and-profile-existence guard before writing run or participant rows. Added a PostgreSQL regression proving a deleted account cannot start a solo run or join a recruiting group run and leaves no membership row.
- Updated the Implementation Map and Privacy Policy to document the lock/recheck boundary.
- Commits: `9024f3a1b6ac3a94a1ecbd22a07698ba842552f3` (Expedition guard, regression and docs), `f6d83c897b17e0b8541ea6300bdac6cc084171cb` (syntax correction after source review).
- Verification: current-head GitHub Actions run [46621845441](https://github.com/VireonNoctis/Moonbyte/actions/runs/46621845441) is still in progress for source head `f6d83c897b17e0b8541ea6300bdac6cc084171cb`. No local Cargo/PostgreSQL test run is claimed.
- No migration, new service, database, external dependency or Discord surface was introduced.

**Next:** inspect current-head PostgreSQL/Clippy results; continue the cross-system idempotency, privacy export/deletion and live interaction review.
