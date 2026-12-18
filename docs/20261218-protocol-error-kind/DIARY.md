# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry includes a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries are never edited.

---

## 2026-12-18T17:37Z — Phase 1: rename the kind in the VM

- Changed the four `"proto"` raises in `src/vm.rs` (`binary`, `neg`, and the two
  `compare` failures) to `"protocol"`.
- The `binary` fallback message now names the lowercase protocol method
  (`add`/`sub`/`mul`/`div`/`mod`) instead of the uppercased opcode.
- Renamed the unit test to
  `protocol_fallback_is_reached_for_non_numeric_operands` and asserted the new
  kind.

## 2026-12-18T17:37Z — Phase 2: core test

- Updated the `tests/core_test.l` assertion from `'proto` to `'protocol`.

## 2026-12-18T17:37Z — Phase 3: documentation and verification

- Updated the living `CORE.md` and `BYTECODE.md` to name `protocol`; marked the
  P4 `proto` decision superseded in place in
  `docs/20261130-initial-implementation/DECISIONS.md`.
- `cargo fmt --check`: clean.
- `cargo clippy --all-targets`: clean.
- `cargo test`: green across the lib (174 unit tests) and every integration
  suite.

## 2026-12-18T17:39Z — Message wording

- Shortened the `binary` fallback message from `no protocol implementation for
  {method} ...` to `no implementation for {method} ...`; the kind is already
  `protocol`, so repeating it in the text was redundant. No test asserted the
  message text, so only the source and the `PLAN.md` quote changed.

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md`:

1. `protocol` is the only dispatch-failure kind; `proto` is gone.
2. The fallback message uses the lowercase protocol method name.
3. Tests and living documentation are updated; the historical P4 decision is
   marked superseded.

Residual: the canonical kind list in
`docs/20261130-initial-implementation/DECISIONS.md` (the "Standard kinds"
bullet) never listed `proto`; it does not list `protocol` either, since that
list predates P9. A future documentation pass could refresh the canonical kind
listing to include `protocol` and the P9-era kinds.
