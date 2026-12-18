//! Shared qualification grammar for symbols and keywords.
//!
//! Symbols and keywords store separate optional namespace and local-name
//! components. Every path that turns user text into one of those values — the
//! reader, the `symbol`/`keyword` constructors, auto-keyword resolution — goes
//! through [`parse_qualified`] so the accepted and rejected spellings never
//! diverge.
//!
//! Grammar (the same for symbols and keywords; the leading `:` of a keyword
//! literal is source syntax and is stripped before parsing):
//!
//! - `foo`      -> no namespace, name `foo`.
//! - `/`        -> no namespace, name `/` (the division symbol).
//! - `ns/foo`   -> namespace `ns`, name `foo`.
//! - `ns//`     -> namespace `ns`, name `/` (a qualified operator spelling).
//! - `/foo`, `foo/`, `//`, `ns/foo/bar`, `a//b` are rejected.

/// The structured components parsed from a symbol or keyword spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Qualified<'a> {
    /// The namespace component, absent for an unqualified name.
    pub namespace: Option<&'a str>,
    /// The local-name component.
    pub name: &'a str,
}

/// Why a spelling is not a valid qualified name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// A namespace separator was present but the namespace side was empty.
    EmptyNamespace,
    /// A namespace separator was present but the local-name side was empty.
    EmptyName,
    /// More than one namespace separator was present (beyond `ns//`).
    TooManySlashes,
}

impl ParseError {
    /// A human-readable, kind-neutral description of the failure.
    pub fn message(self) -> &'static str {
        match self {
            ParseError::EmptyNamespace => "name must have a non-empty namespace",
            ParseError::EmptyName => "name must have a non-empty local name",
            ParseError::TooManySlashes => "name may have at most one namespace separator",
        }
    }
}

/// Parse the namespace and local-name components of a symbol or keyword
/// spelling, using the shared qualification grammar.
pub fn parse_qualified(token: &str) -> Result<Qualified<'_>, ParseError> {
    // The standalone `/` is a valid unqualified local name.
    if token == "/" {
        return Ok(Qualified {
            namespace: None,
            name: "/",
        });
    }
    let Some(index) = token.find('/') else {
        return Ok(Qualified {
            namespace: None,
            name: token,
        });
    };
    let namespace = &token[..index];
    let rest = &token[index + 1..];
    if namespace.is_empty() {
        return Err(ParseError::EmptyNamespace);
    }
    if rest == "/" {
        return Ok(Qualified {
            namespace: Some(namespace),
            name: "/",
        });
    }
    if rest.contains('/') {
        return Err(ParseError::TooManySlashes);
    }
    if rest.is_empty() {
        return Err(ParseError::EmptyName);
    }
    Ok(Qualified {
        namespace: Some(namespace),
        name: rest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(token: &str) -> (Option<&str>, &str) {
        let parsed = parse_qualified(token).unwrap_or_else(|e| panic!("{token:?}: {e:?}"));
        (parsed.namespace, parsed.name)
    }

    #[test]
    fn accepts_unqualified_and_qualified_spellings() {
        assert_eq!(ok("foo"), (None, "foo"));
        assert_eq!(ok("x.y"), (None, "x.y"));
        assert_eq!(ok("/"), (None, "/"));
        assert_eq!(ok("ns/foo"), (Some("ns"), "foo"));
        assert_eq!(ok("some.long.ns/foo"), (Some("some.long.ns"), "foo"));
        assert_eq!(ok("ns//"), (Some("ns"), "/"));
        assert_eq!(ok("ns/+"), (Some("ns"), "+"));
    }

    #[test]
    fn rejects_malformed_spellings() {
        assert_eq!(parse_qualified("/foo"), Err(ParseError::EmptyNamespace));
        assert_eq!(parse_qualified("//"), Err(ParseError::EmptyNamespace));
        assert_eq!(parse_qualified("foo/"), Err(ParseError::EmptyName));
        assert_eq!(parse_qualified("a/b/c"), Err(ParseError::TooManySlashes));
        assert_eq!(parse_qualified("a//b"), Err(ParseError::TooManySlashes));
        assert_eq!(parse_qualified("///"), Err(ParseError::EmptyNamespace));
    }
}
