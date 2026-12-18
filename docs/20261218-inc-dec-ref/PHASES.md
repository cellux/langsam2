# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase is completed as a stable
milestone and records its verification in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean,
`cargo clippy --all-targets` clean, and `cargo test` green.

---

## Phase 1 — Split the family

- Rename the reference-only `swap!` body to `native_swap_ref`; add
  `native_inc_ref`/`native_dec_ref`.
- Make `native_swap` inspect `args[0]` with `vm.symbol_parts`: a symbol expands
  to `(set! sym (f sym args...))`, otherwise it delegates to `native_swap_ref`.
- Keep `inc!`/`dec!` expanding to `swap!`, and register `swap-ref!`/
  `inc-ref!`/`dec-ref!`.

**Verification:** `swap_family_infers_binding_or_reference` unit test.

## Phase 2 — Migrate reference-through-symbol call sites

- `tests/scripts/coll/ref.l`: `swap!` → `swap-ref!`.
- `src/vm.rs::gep_and_swap`: `swap!`/`inc!` on the symbol `r` → `-ref!`.

**Verification:** the golden script suite and the unit test.

## Phase 3 — Tests

- `tests/core_test.l`: binding targets (`inc!`/`dec!`/`swap!` on a local),
  inline references, and symbol-held references via `-ref!`; keep the existing
  inline-reference assertions.
- Extend `wrong_arity_raises_arity` with the `-ref!` forms and `(dec! a b)`.

**Verification:** `cargo test --test core_test` and `cargo test --lib`.

## Phase 4 — Documentation and verification

- `CORE.md`: the mutation table and the inference/`-ref!` note.
- Superseded notes in `docs/20261130-initial-implementation/DECISIONS.md`.
- `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test`.

**Verification:** all commands clean/green.
