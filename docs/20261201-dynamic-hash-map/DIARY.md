# Implementation Diary

## Purpose

This file is an append-only, timestamped log of completed implementation work.
Pending work is tracked only in the `HANDOFF` section at the end.

## 2026-12-01T08:16:49Z — H1–H4 complete

Implemented the dynamic hash-backed map from `PLAN.md`. All four phases in
`PHASES.md` are done.

- Added `src/map.rs`:
  - `Map::Small` / `Map::Promoted` with `INLINE_LIMIT = 32`.
  - `PromotedMap` holds the ordered `Vec<Option<(Value, Value)>>` (tombstones),
    the live count, and `HashMap<u64, Vec<usize>>`.
  - Ordered iteration/live-entry helpers, `value_at`, `is_promoted`,
    `tombstones`, and unit tests.
- `Object::Map` now holds a `Map`; heap `trace`/`kind` follow live entries.
- VM map operations in `src/vm.rs`:
  - Deterministic FNV-1a `hash_key` (float NaN/±0 canonicalisation, content
    hashing for strings, recursive hashing for lists, identity fallback,
    cycle breaking).
  - `validate_key`/`key_is_stable` that recurse through list keys and reject
    nested mutable values; insertion raises `key`, reads treat invalid keys as
    absent.
  - `map_insert` promotes on the 33rd distinct key and never demotes;
    `map_delete` tombstones promoted maps; `map_lookup`/`find_in_promoted`
    resolve collisions with structural equality.
  - `NewMap` builds through the validating insertion path, so literals and
    `put!` agree on promotion, duplicate keys, and errors.
  - `get`, invocation, `contains?`, `put!`, `del!`, `gep`, `len`, `repr`,
    iteration, and equality all consume the new representation; equality is
    order-independent and hash-assisted for promoted maps.
  - `copy`/`deepcopy` rebuild maps from live entries, dropping tombstones.
  - `Vm::alloc_map` remains the raw, non-validating constructor used by the
    reader and by copying; large raw maps are promoted.
- Tests:
  - 18 new `src/vm.rs` tests plus 3 `src/map.rs` unit tests covering sizes
    31/32/33, update-vs-insert promotion, literal-vs-`put!` promotion,
    tombstone/reinsert and iteration ordering, forced collisions, every key
    category (including nested list keys), recursive rejection, invalid
    lookups, identity keys, float canonicalisation, `gep`/`set-ref`,
    duplicate literal keys, copies, and GC.
  - A focused "dynamic hash-backed maps" section added to `tests/core_test.l`.
- Documentation: `DECISIONS.md` (`DH1`–`DH7`), `PHASES.md` (`H1`–`H4`), and
  the `src/map.rs` module docs describe the hybrid representation and its
  threshold.

Verification: `cargo test` passes (159 lib tests plus integration/goldens) and
`cargo clippy --all-targets` is clean. At this point the tree retained its
pre-existing hand formatting; it was reformatted to the rustfmt standard in the
follow-up entry below.

## 2026-12-01T08:25:59Z — Tree reformatted to the rustfmt standard

Decision: formatting is now rustfmt-owned rather than hand-maintained, so
future editors can run `cargo fmt`/`cargo clippy` and trust the result.

- Added `rustfmt.toml` pinning `edition = "2021"` (the crate's edition) so a
  bare `rustfmt <file>` behaves the same as `cargo fmt`.
- Ran `cargo fmt` over the whole tree. The change is purely line wrapping:
  18 Rust files touched, no semantic edits. Only the reformat touches files
  unrelated to the map work (`bytecode`, `compiler`, `embedded`, `main`,
  `protocols`, `reader`, `types`, and the integration tests).
- Verified `cargo fmt --check` is clean (and `rustfmt --check <file>` with the
  config), `cargo clippy --all-targets` is clean, and `cargo test` still passes
  (16 test binaries).

Standard workflow for future editors:

    cargo fmt
    cargo clippy --all-targets
    cargo test

## HANDOFF

No pending work. Optional follow-ups, none of which are required by `PLAN.md`:

- Add a micro-benchmark comparing small vs promoted lookup if a bench harness
  is introduced.
- Consider compacting promoted maps once tombstones dominate, if profiling
  shows it matters.
- `PLAN.md` explicitly defers demotion/compaction; revisit only with evidence.
