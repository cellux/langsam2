# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## NS1. Structured storage with an interned component pool

**Status:** accepted

`Object::Symbol` and `Object::Keyword` carry
`namespace: Option<InternedText>` and `name: InternedText`. `InternedText` is a
reference-counted string handle with content-based equality/hashing, produced
only by `Heap::intern_text`. Symbols and keywords are interned by their
`(namespace, name)` pair; component text is shared between the two kinds.

Component text is used only by permanently interned symbols/keywords, so it may
remain permanently interned in this milestone. Ordinary Langsam strings are
never wrapped in `InternedText`, so they stay non-interned and collectable.

## NS2. One shared qualification grammar

**Status:** accepted

`src/naming.rs::parse_qualified` is the single grammar for the reader,
auto-keyword resolution, and the `symbol`/`keyword` constructors. It returns
structured components:

- `foo`, `x.y`, `/` are unqualified.
- `ns/foo` is namespace `ns`, name `foo`.
- `ns//` is namespace `ns`, name `/`.
- `/foo`, `foo/`, `//`, `a//b`, and `a/b/c` are rejected.

The reader maps failures to `read` errors; the constructors map them to `cast`
errors.

## NS3. Structured resolution, no textual splitting

**Status:** accepted

`Vm::resolve_parts(namespace, symbol_namespace, name)` implements the D7 order
with structured components. A qualified name resolves its namespace component
first as an alias, then as a full namespace name, then looks up the local name.
Unqualified names walk refer, namespace, core var, and core refer. The obsolete
`split_once('/')` path is removed. `resolve_var_in`/`resolve_var` remain as
unqualified-name wrappers.

## NS4. Internal accessors and unqualified validation

**Status:** accepted

`symbol_parts`/`keyword_parts` expose structured components.
`plain_symbol_name`/`plain_keyword_name` return the local name only when the
value is unqualified. Special-form recognition, pattern heads, and
binding/definition names require unqualified symbols; a qualified binding name
is a `syntax` error. Narrowly scoped text extraction (`name_string`, `text_of`)
remains for `require`/`alias`/`refer`/`gensym`/namespace APIs. No generic
`symbol_full_name`/`keyword_full_name` helper is introduced.

*Superseded (NS10, NS11):* the unqualified-only guard is now named
`unqualified_symbol_name`/`unqualified_keyword_name`. `symbol_name`/
`keyword_name` are generic local-name accessors (NS11).

## NS5. `name` and `namespace` semantics

**Status:** superseded by the 20261218 `drop-namespace-and-name` milestone

`(name x)` accepts only symbols and keywords and returns only the local
component; any other input raises a `type` error. `(namespace x)` accepts only
symbols and keywords and returns the written namespace as an ordinary
(non-interned) string, or `nil` when unqualified. `eq` on two results of either
function is not promised; `=` is.

*Superseded:* the two generic, mixed-kind accessors `name` and `namespace` are
removed. Their behavior is split into the type-specific `symbol-name`,
`symbol-namespace`, `symbol-parts`, `keyword-name`, `keyword-namespace`, and
`keyword-parts` accessors (see
`docs/20261218-drop-namespace-and-name/`). The allocation and `=`-vs-`eq`
semantics are unchanged.

## NS6. Constructors parse and preserve

**Status:** accepted

`(symbol x)`/`(keyword x)` parse string input with `parse_qualified` and
preserve the structured components of an existing symbol or keyword. Malformed
string input raises a `cast` error; a non-symbol/keyword/string raises a `type`
error.

## NS7. `Showable` loses `name`

**Status:** accepted

The built-in `Showable` protocol now contains only `repr` and `str`. The old
`Showable/name` extension point is removed so `name` has one uniform
symbol/keyword-only meaning.

## NS8. Historical records marked superseded

**Status:** accepted

The `docs/20261130-initial-implementation/` records stated that `a/b/c` is a
plain symbol and described `namespace/protocol/method` resolution as
implemented. Those statements are now marked superseded in place rather than
rewritten, per the milestone's history policy. The three-component form is
deferred; protocol dispatch remains explicit.

## NS9. Identity hashing retained

**Status:** accepted

Symbols and keywords keep identity hashes. Because equal `(namespace, name)`
pairs intern to one object, identity hashing remains consistent with `=`
without changing map-key behavior.

## NS10. Accessor naming

**Status:** superseded by NS11

`plain_symbol_name`/`plain_keyword_name` are renamed to `symbol_name` and
`keyword_name`. The contract is unchanged: each returns the local name only for
an *unqualified* symbol/keyword and `None` otherwise. The doc comments state
this explicitly, and `symbol_parts`/`keyword_parts` remain the accessors that
expose the namespace component. This supersedes the names in NS4 only.

## NS11. Generic vs. unqualified accessors

**Status:** accepted

`symbol_name`/`keyword_name` are *total* local-name accessors: they return the
local component of any symbol/keyword, qualified or not. Requiring an
unqualified name is a separate, explicitly named operation:
`unqualified_symbol_name`/`unqualified_keyword_name` return `Some(name)` only
when the namespace component is absent, and `None` otherwise.

The 34 guard call sites (special-form and pattern head recognition, binding
and definition names, `:keys`/`&`/`&opt`, protocol/type names, require option
keywords) now call the `unqualified_*` accessors, so a qualified name can never
be mistaken for a plain one. `symbol_parts`/`keyword_parts` remain the
accessors that expose both components.

This supersedes NS10: the guard keeps its behavior but gets a name that says
what it requires, while `symbol_name`/`keyword_name` mean what their names
suggest.
