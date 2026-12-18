# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry includes a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries are never edited.

---

## 2026-12-18T21:17Z — Phases 1–2: split the family

- Renamed the reference-only `native_swap` body to `native_swap_ref` and added
  `native_inc_ref`/`native_dec_ref`.
- `native_swap` now checks `vm.symbol_parts(args[0])`: a symbol expands to
  `(set! sym (f sym args...))`; anything else delegates to `native_swap_ref`.
  `inc!`/`dec!` still expand to `swap!`; `inc-ref!`/`dec-ref!` to `swap-ref!`.
- Registered `swap-ref!`/`inc-ref!`/`dec-ref!`.
- Migrated the reference-through-a-symbol call sites to the `-ref!` variants:
  `tests/scripts/coll/ref.l` and `gep_and_swap` in `src/vm.rs`.

## 2026-12-18T21:17Z — Phases 3–4: tests, docs and verification

- Added the `src/vm.rs` unit test `swap_family_infers_binding_or_reference`
  (binding targets, inline references, symbol-held references via `-ref!`, and
  the rebinding-not-mutating case for `(inc! r)`).
- `tests/core_test.l`: added binding-target and `-ref!` coverage alongside the
  existing inline-reference assertions.
- Extended `wrong_arity_raises_arity` with the `-ref!` forms.
- `CORE.md`: rewrote the mutation table and added the inference/`-ref!` note.
- Marked the historical "operate on references" statements superseded in
  `docs/20261130-initial-implementation/DECISIONS.md`.
- `cargo fmt --check`: clean.
- `cargo clippy --all-targets`: clean.
- `cargo test`: green across the lib (176 unit tests) and every integration
  suite.

## 2026-12-18T21:22Z — Strict separation (supersedes the fallback)

- Removed the automatic fallback: `set!`/`swap!`/`inc!`/`dec!` now require a
  symbol target and raise `syntax` otherwise, naming the matching `-ref!` form.
  (`src/compiler.rs` `compile_set`; `native_swap`/`native_inc`/`native_dec`.)
- Removed the now-unused `build_list_form`/`build_call_with_head`/
  `build_call_form` compiler helpers.
- `reference_set` reports kind `set-ref` and says `set-ref!` in its messages.
- Migrated the remaining expression targets: `tests/core_test.l`
  (`swap-ref!`/`inc-ref!`/`dec-ref!` for `gep` targets) and
  `tests/tuple_struct.rs` (`set-ref!` on a tuple slice, kind `set-ref`).
- Rewrote `swap_family_infers_binding_or_reference` as
  `swap_family_separates_binding_and_reference`, asserting the binding forms,
  the `-ref!` forms, the `syntax` errors for non-symbol bare targets, and the
  `set-ref` error.
- Recorded IR6 in `DECISIONS.md` (superseding IR1/IR2) and updated `CORE.md`.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` are green.

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md`:

1. `set!`/`swap!`/`inc!`/`dec!` rebind a binding only (symbol target).
2. `set-ref!`/`swap-ref!`/`inc-ref!`/`dec-ref!` write through a `Reference`
   only.
3. No automatic fallback; a non-symbol bare target is a `syntax` error that
   names the `-ref!` form.
4. Tests, `CORE.md`, and the historical decisions are updated.

Residual, intentionally out of scope: plain locals remain unboxed registers and
are still not first-class references; `inc!` on a symbol holding a `Reference`
rebinds the symbol (and `+` on a `Reference` raises `protocol`) — use
`inc-ref!`.
