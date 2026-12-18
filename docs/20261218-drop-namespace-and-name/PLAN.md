# Drop generic `name` and `namespace` accessors

## Goal

Replace the generic `name` and `namespace` functions in `langsam.core` with type-specific symbol and keyword accessors. This avoids reserving the very common word `name` in ordinary Langsam code while preserving explicit access to symbol and keyword components.

## Scope

The change is a deliberate breaking public API change:

- Remove `name` from `langsam.core`.
- Remove `namespace` from `langsam.core`.
- Add these six unary functions:
  - `symbol-name`
  - `symbol-namespace`
  - `keyword-name`
  - `keyword-namespace`
  - `symbol-parts`
  - `keyword-parts`
- Update implementation, tests, documentation, examples, and comments that refer to the old API or describe its behavior.

No compatibility aliases for `name` or `namespace` will remain. This removes only the two core bindings: the words remain valid ordinary symbols and identifiers for local bindings, parameters, fields, and user-defined names. Internal Rust helper names are implementation details and do not need to be renamed solely because they contain `name` or `namespace`.

## Semantics

Each accessor accepts exactly one argument. Wrong arity raises the existing `arity` error. A value of the wrong type, or any nonmatching value, raises a `type` error:

- `symbol-name` accepts only symbols.
- `symbol-namespace` accepts only symbols.
- `keyword-name` accepts only keywords.
- `keyword-namespace` accepts only keywords.
- `symbol-parts` accepts only symbols.
- `keyword-parts` accepts only keywords.

For a qualified value, the namespace is the namespace written on the value. It is not resolved through aliases and does not consult the current namespace.

Name and namespace accessors return ordinary runtime strings. The name is the local component. The namespace is the written namespace component, or `nil` for an unqualified value.

The parts accessors return immutable runtime tuples using `[namespace name]` syntax. The namespace slot is an ordinary string for qualified values and `nil` otherwise; the name slot is always an ordinary string. The tuple must therefore have the same shape for symbols and keywords.

Examples:

```lisp
(symbol-name 'foo)       ; "foo"
(symbol-name 'ns/foo)    ; "foo"
(symbol-namespace 'foo)  ; nil
(symbol-namespace 'ns/foo) ; "ns"
(symbol-parts 'ns/foo)   ; ["ns" "foo"]

(keyword-name :foo)       ; "foo"
(keyword-name :ns/foo)    ; "foo"
(keyword-namespace :foo)  ; nil
(keyword-namespace :ns/foo) ; "ns"
(keyword-parts :ns/foo)   ; ["ns" "foo"]
```

The returned strings are ordinary allocated strings. Content equality with `=` is expected; object identity with `eq` is not promised.

## Implementation approach

1. Inspect the native registration and accessor helpers in `src/vm.rs`.
2. Replace the current generic native functions with six type-specific natives, reusing the existing kind-specific symbol and keyword component helpers where appropriate.
3. Ensure each function distinguishes symbols from keywords and reports a `type` error for mismatches and other values.
4. Construct the parts results as immutable tuples, allocating ordinary strings for the namespace and name components.
5. Remove the old core registrations and register the six new functions in their place.
6. Search the complete repository for old public API references and update source comments, tests, docs, and examples. Preserve the documented distinction between tuples (`[...]`) and vectors (`@[...]`). Correct living documentation that contradicts the current syntax or API, including stale tuple/vector wording and stale `Showable/name` listings.
7. Preserve completed historical plans, phases, and diary entries as historical records. Where a prior decision document describes the replaced API, retain its original decision text and mark it as superseded by the new milestone rather than rewriting its historical account.

Internal Rust helper names may remain type-specific or generic as appropriate; the public Langsam API must expose only the six new accessors.

## Verification

Add or update tests covering:

- Qualified and unqualified symbols for all symbol accessors.
- Qualified and unqualified keywords for all keyword accessors.
- `nil` namespace slots for unqualified values.
- Exact tuple shape and immutable tuple type for both parts functions.
- `/` and `ns//` edge cases supported by the existing qualified-name grammar.
- Type errors for symbol accessors passed keywords, keyword accessors passed symbols, and all accessors passed unrelated values.
- Arity errors for zero and multiple arguments.
- Written namespace preservation when aliases exist; no alias resolution.
- Ordinary-string result behavior and content equality versus identity.
- Absence of the old `name` and `namespace` bindings.

Run the repository's Rust formatting, lint, unit/integration tests, and Langsam core test suite. Search again after implementation to ensure no stale user-facing references to the removed functions remain.

## Compatibility

This change intentionally breaks code using `(name x)` or `(namespace x)`. No deprecation period, compatibility shim, or migration guide is needed because Langsam has no users yet.
