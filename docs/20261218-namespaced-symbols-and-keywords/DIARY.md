# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry must include a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries must never be edited.

---

## 2026-12-18T08:29Z — Phase 1: structured storage and component pool

- `Object::Symbol`/`Object::Keyword` now hold
  `namespace: Option<InternedText>` + `name: InternedText`.
- Added `InternedText` (reference-counted, content `Eq`/`Hash`, `Borrow<str>`)
  and `Heap::intern_text`.
- `Heap::intern_symbol`/`intern_keyword` take `(Option<&str>, &str)` and key
  their tables by `(Option<InternedText>, InternedText)`.
- Updated GC and heap tests; ordinary strings remain non-interned.

## 2026-12-18T08:29Z — Phase 2: shared qualification grammar

- Added `src/naming.rs` (`parse_qualified`, `Qualified`, `ParseError`) and
  registered the module. Unit tests cover accepted and rejected spellings.

## 2026-12-18T08:29Z — Phase 3: VM accessors, resolution, natives

- Replaced `symbol_name`/`keyword_name` with
  `symbol_parts`/`keyword_parts`/`plain_symbol_name`/`plain_keyword_name`.
- Added `alloc_symbol_parts`/`alloc_keyword_parts` and `resolve_parts`;
  `resolve_var_in`/`resolve_var` are now unqualified wrappers.
- `name` returns only the local component for symbols/keywords (else `type`
  error); added `namespace`; `symbol`/`keyword` parse the shared grammar and
  preserve existing components (`name_parts`).
- Removed `Showable/name`.
- Updated `str`, `repr`, diagnostics, macro expansion, and namespace handling.

## 2026-12-18T08:29Z — Phase 4: reader integration

- Symbols and keywords are parsed into structured components; auto-keywords
  store the resolved namespace.
- Replaced `validate_keyword_name` with the shared parser.
- Added the `tests/scripts/reader/qualified.l` golden fixture and reader unit
  tests for accepted/rejected spellings.

## 2026-12-18T08:29Z — Phase 5: compiler integration

- `compile_symbol`/`resolve_name` use `(namespace, name)` components.
- Special forms and pattern heads match unqualified names only; a qualified
  head is an ordinary call.
- Binding names, `def`/`defn`/`defmacro`/`declare`, `deftype`, and protocol
  method names require unqualified symbols.
- `qualify-symbol`/`resolve-symbol` resolve structured components.

## 2026-12-18T08:29Z — Phase 6: protocols, types, diagnostics

- Protocol and type consumers use the new accessors; `Showable` is
  `repr`/`str` only.
- `repr`/`str` reconstruct `ns/name` and `:ns/name` from components.

## 2026-12-18T08:29Z — Phase 7: tests and documentation

- Extended `tests/core_test.l` with name/namespace, constructor, alias
  preservation vs `qualify-symbol`, `/` and `ns//`, rejection, interning,
  non-interned result strings, and repr/read round trips.
- Added VM unit tests for the same behaviors.
- Marked the superseded 20261130 records in place and recorded
  `DECISIONS.md`/`PHASES.md`.

## 2026-12-18T08:29Z — Verification

- `cargo fmt --check`: clean.
- `cargo test`: green across the lib (171 unit tests) and every integration
  suite (core_test, reader, macros, modules, p14, protocols, types, hashable,
  tuple_struct, cli, and the rest).

## 2026-12-18T08:33Z — Accessor rename

- Renamed the unqualified-only accessors `plain_symbol_name`/
  `plain_keyword_name` to `symbol_name`/`keyword_name`. Behavior is unchanged
  (local name only when unqualified, else `None`); doc comments now state the
  contract explicitly and point to `symbol_parts`/`keyword_parts` for the
  namespace component.
- Recorded NS10 in `DECISIONS.md` and marked the NS4 names superseded.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` are green.

## 2026-12-18T08:37Z — Generic vs. unqualified accessors

- `symbol_name`/`keyword_name` are now total local-name accessors: they return
  the local component for any symbol/keyword, qualified or not.
- Added `unqualified_symbol_name`/`unqualified_keyword_name`; the 34 guard call
  sites (special-form/pattern heads, bindings and definitions, `:keys`/`&`/
  `&opt`, protocol/type names, require option keywords) use them.
- `native_name` uses the generic accessors.
- Added a unit test distinguishing qualified and unqualified accessor results.
- Recorded NS11 in `DECISIONS.md` (superseding NS10) and marked the NS4 note.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` are green.

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md` §6:

1. `cargo fmt --check` and `cargo test` pass.
2. Existing expectations were updated intentionally.
3. Reader and constructors share `parse_qualified`.
4. Qualified aliases resolve through structured components, without textual
   splitting.
5. Quoted qualified symbols preserve their written namespace.
6. `name`/`namespace` have the specified type and allocation semantics.
7. Symbol/keyword identity is pair-based and cross-kind independent.
8. Ordinary strings remain non-interned and separately collectable.
9. Repr/read round trips preserve structured components.
10. No executable source relies on the rejected three-component form.
11. `Showable` contains only `repr` and `str`.

Residual, intentionally deferred: `namespace/protocol/method` resolution
remains unimplemented (protocol dispatch is explicit), and interned component
text remains permanently resident rather than GC-managed.
