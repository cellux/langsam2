# Arity consistency: wrong argument counts raise `arity`

## Goal

Finish the arity cleanup started by RV4: every native (including native macros)
and every built-in callable raises the `arity` error kind when called with the
wrong number of arguments, instead of a semantic kind such as `syntax`,
`invoke`, `type`, `slice`, or `format`. Fixing this also stops extra arguments
from being silently ignored.

## Scope

Affected natives:

- macros: `macroexpand-1`, `macroexpand`, `with-gensyms`, `def-`, `defn`/
  `defn-`, `assert`, `swap!`, `inc!`, `dec!`, `when-let`, `while-let`,
  `when-match`, `while-match`, `cond-let`, `cond-match`, `defprotocol`,
  `extend-type`, `deftype`;
- functions: `apply`, `slice`, `throw`, `raise`, `require`, `in-ns`, `refer`,
  `eval`, `format`, `read-string`.

Affected built-in callables (the invocation fast paths):

- keyword, map, struct, vector, tuple, and vector-slice invocation — exactly one
  argument;
- `Type` descriptor invocation — exactly one argument;
- protocol method values — at least one argument (the receiver).

Out of scope, intentionally:

- Special forms (`def`, `fn`, `let`, `if`, `quote`, …) keep their `syntax`
  errors: they are compiler forms, and a malformed form is a syntax problem.
- `ex-kind`/`ex-message` stay total and return `nil` for a missing payload.
- `gc` continues to take no meaningful arguments.
- Macro arity errors still surface at expansion time; the kind is now `arity`,
  but they are not catchable by `try`.

## Semantics

Exactly as RV4 but applied uniformly:

- fixed arity N → `arity`, `expected N arguments, got M`;
- minimum N → `arity`, `expected at least N arguments, got M`;
- range min..=max → `arity`, `expected min to max arguments, got M`.

A wrong argument count never depends on the argument values, so it is always
detected before any type/shape check.

## Implementation approach

1. Add `arity_error_min(min, actual)` and `arity_error_range(min, max, actual)`
   beside `arity_error`, and make them `pub(crate)` for `protocols.rs`/
   `types.rs`.
2. Replace each arg-count guard's non-`arity` error with the matching helper,
   and reject extra arguments for fixed-arity natives/callables.
3. Leave value/shape guards (`name must be an unqualified symbol`, `bindings
   must be a vector`, `:refer expects a vector`, …) as `syntax`/`type`.

## Verification

- A Rust unit test enumerating every affected expression asserts kind `arity`.
- `tests/core_test.l` asserts the catchable runtime cases and the built-in
  callables.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` clean.
