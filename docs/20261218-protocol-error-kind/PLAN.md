# Rename the `proto` error kind to `protocol`

## Goal

Rename the arithmetic/comparison dispatch-failure error kind from the P4-era
abbreviation `proto` to `protocol`, the name the P9 decisions already use for
"no implementation found". This removes the last ambiguity between `proto`
(operation dispatch failure) and `protocol` (protocol machinery), and drops an
undocumented kind that is absent from the canonical kind list.

## Background

`proto` is a remnant of the P4 protocol stub (`BYTECODE.md`, `DECISIONS.md`
D4 #4): before protocols existed, the arithmetic/comparison opcodes' inline
fallback for non-numeric operands raised a placeholder kind `proto`, intending
P9 to replace the hook. P9 added real protocol dispatch and uses the kind
`protocol` in `src/protocols.rs`, and the P9 decisions state that a failed
dispatch should raise `protocol`. The fallback was never renamed.

## Scope

- The four `Error::exception("proto", ...)` sites in `src/vm.rs`: the `binary`
  arithmetic fallback, `neg`, and the two `compare` failures.
- The `src/vm.rs` unit test asserting the old kind.
- The `tests/core_test.l` assertion using `'proto`.
- Living documentation that names the old kind (`CORE.md`, `BYTECODE.md`) and a
  superseded note on the historical P4 decision.

## Semantics

The behavior is unchanged apart from the kind symbol:

- `(+ "a" 1)` → kind `protocol`, `no implementation for add on a String and a Int`.
- `(- "a")` → kind `protocol`, `cannot negate a String`.
- `(cmp "a" 1)` / `(< "a" 1)` → kind `protocol`, `cannot compare a String and a Int`.
- A `Comparable`/`cmp` implementation returning a non-`Int` → kind `protocol`.

The `binary` fallback message now names the lowercase protocol method (`add`,
`sub`, `mul`, `div`, `mod`) instead of the uppercased opcode (`ADD`), matching
`arithmetic_method` and the protocol method names.

This intentionally breaks code matching `ex-kind` against `'proto`; there are
no users, so no alias is retained.

## Verification

- Rust unit tests and `tests/core_test.l` assert the new kind.
- A repository search confirms no remaining `proto` kind references (the word
  `protocol` and the `FunctionProto` internal type are unaffected).
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` clean.
