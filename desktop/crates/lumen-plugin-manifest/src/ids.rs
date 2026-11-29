//! ID-Regeln (Plugin, Param, Befehl) und reservierte Praefixe.

pub const RESERVED_PREFIXES: &[&str] = &["lumen", "builtin", "core", "plugin", "system", "mrd"];

fn seg_ok(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `^[a-z0-9-]{2,32}\.[a-z0-9-]{2,48}$`
pub fn is_plugin_id(id: &str) -> bool {
    match id.split_once('.') {
        Some((p, n)) => seg_ok(p, 2, 32) && seg_ok(n, 2, 48),
        None => false,
    }
}

/// Herausgeber-Praefix einer gueltigen Plugin-ID.
pub fn prefix(id: &str) -> &str {
    id.split_once('.').map_or(id, |(p, _)| p)
}

/// `^[a-z][a-z0-9]*(-[a-z0-9]+)*$`
pub fn is_param_id(id: &str) -> bool {
    let mut parts = id.split('-');
    let first = parts.next().unwrap_or("");
    let alnum = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    first.as_bytes().first().is_some_and(u8::is_ascii_lowercase) && alnum(first) && parts.all(alnum)
}

/// Namen, die die Ausdrucks-Minisprache selbst belegt (`enabled-when`).
pub const EXPR_HOST_IDENTS: &[&str] = &["selection", "editor", "library", "true", "false"];

/// WGSL-Schluesselwoerter und reservierte Woerter (WGSL-Spec, Abschnitte
/// "Keyword Summary" und "Reserved Words"), nur die kleingeschriebenen:
/// Param-IDs sind klein, im WGSL werden sie mechanisch snake_case.
pub const WGSL_RESERVED: &[&str] = &[
    // Schluesselwoerter
    "alias",
    "break",
    "case",
    "const",
    "const_assert",
    "continue",
    "continuing",
    "default",
    "diagnostic",
    "discard",
    "else",
    "enable",
    "false",
    "fn",
    "for",
    "if",
    "let",
    "loop",
    "override",
    "requires",
    "return",
    "struct",
    "switch",
    "true",
    "var",
    "while",
    // reservierte Woerter
    "abstract",
    "active",
    "alignas",
    "alignof",
    "as",
    "asm",
    "asm_fragment",
    "async",
    "attribute",
    "auto",
    "await",
    "become",
    "binding_array",
    "cast",
    "catch",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "coherent",
    "column_major",
    "common",
    "compile",
    "compile_fragment",
    "concept",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "crate",
    "debugger",
    "decltype",
    "delete",
    "demote",
    "demote_to_helper",
    "do",
    "dynamic_cast",
    "enum",
    "explicit",
    "export",
    "extends",
    "extern",
    "external",
    "fallthrough",
    "filter",
    "final",
    "finally",
    "friend",
    "from",
    "fxgroup",
    "get",
    "goto",
    "groupshared",
    "highp",
    "impl",
    "implements",
    "import",
    "inline",
    "instanceof",
    "interface",
    "layout",
    "lowp",
    "macro",
    "macro_rules",
    "match",
    "mediump",
    "meta",
    "mod",
    "module",
    "move",
    "mut",
    "mutable",
    "namespace",
    "new",
    "nil",
    "noexcept",
    "noinline",
    "nointerpolation",
    "noperspective",
    "null",
    "nullptr",
    "of",
    "operator",
    "package",
    "packoffset",
    "partition",
    "pass",
    "patch",
    "pixelfragment",
    "precise",
    "precision",
    "premerge",
    "priv",
    "protected",
    "pub",
    "public",
    "readonly",
    "ref",
    "regardless",
    "register",
    "reinterpret_cast",
    "require",
    "resource",
    "restrict",
    "self",
    "set",
    "shared",
    "sizeof",
    "smooth",
    "snorm",
    "static",
    "static_assert",
    "static_cast",
    "std",
    "subroutine",
    "super",
    "target",
    "template",
    "this",
    "thread_local",
    "throw",
    "trait",
    "try",
    "type",
    "typedef",
    "typeid",
    "typename",
    "typeof",
    "union",
    "unless",
    "unorm",
    "unsafe",
    "unsized",
    "use",
    "using",
    "varying",
    "virtual",
    "volatile",
    "wgsl",
    "where",
    "with",
    "writeonly",
    "yield",
];

/// Param-ID, die mit der Minisprache oder (als snake_case) mit WGSL kollidiert.
pub fn is_reserved_param_id(id: &str) -> bool {
    let snake = id.replace('-', "_");
    EXPR_HOST_IDENTS.contains(&id) || WGSL_RESERVED.contains(&snake.as_str())
}
