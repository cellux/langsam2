//! Embedded Langsam source modules (D10).
//!
//! Sources are baked into the binary with `include_str!`; there is no runtime
//! filesystem module lookup, no dynamic loading, and no precompiled-bytecode
//! module format.

/// The core library, loaded into `langsam.core` at startup.
pub const CORE: &str = include_str!("core.l");

/// Additional embedded modules as `(name, source)` (D10). `core.l` requires
/// and refers the P14 facilities so they are available unqualified.
pub const MODULES: &[(&str, &str)] = &[
    (
        "langsam.multimethod",
        include_str!("modules/multimethod.l"),
    ),
    ("langsam.schema", include_str!("modules/schema.l")),
    (
        "langsam.ordered-map",
        include_str!("modules/ordered_map.l"),
    ),
];
