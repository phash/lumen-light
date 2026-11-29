//! Lizenz- und Quell-URL-Regeln fuer den Marketplace.

/// OSI-anerkannte Lizenzen als SPDX-IDs (Auswahl der gaengigen; erweiterbar).
pub const OSI_LICENSES: &[&str] = &[
    "0BSD",
    "AFL-3.0",
    "AGPL-3.0-only",
    "AGPL-3.0-or-later",
    "Apache-2.0",
    "Artistic-2.0",
    "BSD-1-Clause",
    "BSD-2-Clause",
    "BSD-2-Clause-Patent",
    "BSD-3-Clause",
    "BSL-1.0",
    "CDDL-1.0",
    "ECL-2.0",
    "EPL-1.0",
    "EPL-2.0",
    "EUPL-1.1",
    "EUPL-1.2",
    "GPL-2.0-only",
    "GPL-2.0-or-later",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "ISC",
    "LGPL-2.1-only",
    "LGPL-2.1-or-later",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "MIT",
    "MIT-0",
    "MPL-2.0",
    "MS-PL",
    "MulanPSL-2.0",
    "NCSA",
    "OFL-1.1",
    "OSL-3.0",
    "PostgreSQL",
    "UPL-1.0",
    "Unlicense",
    "Zlib",
];

/// SPDX-Ausdruck aus OSI-IDs, nur mit `OR`/`AND` verbunden (ohne Klammern, ohne `WITH`).
pub fn is_osi_expression(expr: &str) -> bool {
    let mut want_id = true;
    let mut seen = false;
    for tok in expr.split(' ') {
        if want_id {
            if !OSI_LICENSES.contains(&tok) {
                return false;
            }
            seen = true;
        } else if tok != "OR" && tok != "AND" {
            return false;
        }
        want_id = !want_id;
    }
    seen && !want_id
}

/// `https://<host>[:port][/pfad]`, Host aus Buchstaben, Ziffern, `.` und `-`, ohne Nutzerangabe.
pub fn is_https_source(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.len() > 512 || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => authority,
    };
    !host.is_empty()
        && host.contains('.')
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}
