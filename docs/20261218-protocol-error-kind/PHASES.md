# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase is completed as a stable
milestone and records its verification in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean,
`cargo clippy --all-targets` clean, and `cargo test` green (see `DIARY.md`).

---

## Phase 1 — Rename the kind in the VM

- Change the four `"proto"` raises in `src/vm.rs` (`binary`, `neg`, and the two
  `compare` failures) to `"protocol"`.
- Use the lowercase protocol method name in the `binary` fallback message.
- Rename the unit test and assert the new kind.

**Verification:** `src/vm.rs` unit tests.

## Phase 2 — Core test

- Update the `tests/core_test.l` assertion from `'proto` to `'protocol`.

**Verification:** `cargo test --test core_test`.

## Phase 3 — Documentation and verification

- Name the new kind in the living `CORE.md` and `BYTECODE.md`.
- Mark the P4 `proto` decision superseded in place, pointing at this milestone.
- Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`.

**Verification:** all commands clean/green.
