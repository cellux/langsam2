# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## DN1. Type-specific public accessors, no aliases

**Status:** accepted

The generic `name` and `namespace` core bindings are removed outright. The
public API exposes exactly six unary natives: `symbol-name`,
`symbol-namespace`, `symbol-parts`, `keyword-name`, `keyword-namespace`, and
`keyword-parts`. No compatibility alias, shim, or deprecation period is kept.
Each accessor accepts one argument of its own kind; a keyword passed to a
symbol accessor (or vice versa) and any unrelated value raise a `type` error.
Wrong arity raises the existing `arity` error.

This frees the ordinary word `name` for user bindings, parameters, fields, and
functions while removing the mixed-kind dispatch from the public surface.

## DN2. Parts tuple shape

**Status:** accepted

`symbol-parts` and `keyword-parts` return an immutable runtime tuple using
`[namespace name]` syntax. The namespace slot is an ordinary string for a
qualified value and `nil` otherwise; the name slot is always an ordinary
string. Symbols and keywords therefore yield the same tuple shape. The tuple
is immutable, so mutating operations raise the existing immutability error.

## DN3. Ordinary, non-interned result strings

**Status:** accepted

Every string returned by the six accessors is an ordinary allocated runtime
string, not interned component text. Content equality with `=` holds; object
identity with `eq` is not promised. This matches NS5's allocation semantics and
keeps the interned component pool private to symbols and keywords.

## DN4. Internal accessor cleanup

**Status:** accepted

With `native_name` gone, the generic Rust helpers `Vm::symbol_name`/
`keyword_name` had no non-test callers and were removed. The structured
`symbol_parts`/`keyword_parts` accessors and the guard-oriented
`unqualified_symbol_name`/`unqualified_keyword_name` accessors remain. Internal
Rust helper names are implementation details and are not part of the public
Langsam API.

## DN5. Documentation policy

**Status:** accepted

`docs/20261130-initial-implementation/CORE.md` is living language
documentation, so it is corrected in place: the six accessors are documented
and the stale `Showable`/`repr str name` listing becomes `repr str`.
Historical records are not rewritten: the prior decision documents
(`20261130-initial-implementation/DECISIONS.md` and
`20261218-namespaced-symbols-and-keywords/DECISIONS.md`) keep their original
text and gain an in-place note marking the replaced API superseded by this
milestone.
