//! Manifests read and edited as TOML (0.14; ChatGPT's finding 5 on 0.12.0).
//! Until then `Cargo.toml` and `Hrs.toml` were read line by line, and the
//! forms TOML allows beside `name = { path = "…" }` were missed: a
//! dependency in a table of its own, `[dependencies.mylib]`; a dotted key,
//! `mylib.path = …`; an inline table without spaces; a quoted key; a comment
//! after a value. `toml_edit` reads every form and, when `hrs add` or `hrs
//! migrate` writes a file, keeps its comments and layout.

pub use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

/// The document, or the parser's message.
pub fn parse(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>().map_err(|e| e.to_string().trim_end().to_string())
}

/// The kinds of dependency table Cargo reads.
pub const DEPENDENCY_KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// Every dependency table of a manifest, by its dotted name:
/// `dependencies`, `dev-dependencies`, `build-dependencies`, and each
/// `target.'cfg(..)'.dependencies` and its kin.
pub fn dependency_tables(doc: &DocumentMut) -> Vec<(String, &dyn TableLike)> {
    let mut out: Vec<(String, &dyn TableLike)> = Vec::new();
    for kind in DEPENDENCY_KINDS {
        if let Some(t) = doc.get(kind).and_then(Item::as_table_like) {
            out.push((kind.to_string(), t));
        }
    }
    if let Some(targets) = doc.get("target").and_then(Item::as_table_like) {
        for (cfg, item) in targets.iter() {
            let Some(target) = item.as_table_like() else { continue };
            for kind in DEPENDENCY_KINDS {
                if let Some(t) = target.get(kind).and_then(Item::as_table_like) {
                    out.push((format!("target.{cfg}.{kind}"), t));
                }
            }
        }
    }
    out
}

/// The same tables, to edit, each passed to `f` with its dotted name.
pub fn each_dependency_table_mut(doc: &mut DocumentMut, f: &mut dyn FnMut(&str, &mut dyn TableLike)) {
    for kind in DEPENDENCY_KINDS {
        if let Some(t) = doc.get_mut(kind).and_then(Item::as_table_like_mut) {
            f(kind, t);
        }
    }
    if let Some(targets) = doc.get_mut("target").and_then(Item::as_table_like_mut) {
        for (cfg, item) in targets.iter_mut() {
            let Some(target) = item.as_table_like_mut() else { continue };
            for kind in DEPENDENCY_KINDS {
                if let Some(t) = target.get_mut(kind).and_then(Item::as_table_like_mut) {
                    f(&format!("target.{cfg}.{kind}"), t);
                }
            }
        }
    }
}

/// The names of every dependency, in every dependency table, in order,
/// each once.
pub fn dependency_names(doc: &DocumentMut) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, t) in dependency_tables(doc) {
        for (k, _) in t.iter() {
            if !out.iter().any(|n| n == k) {
                out.push(k.to_string());
            }
        }
    }
    out
}

/// A dependency's `path`, in whichever form it is written.
pub fn dependency_path(item: &Item) -> Option<&str> {
    item.as_table_like()?.get("path")?.as_str()
}

/// A string at `table.key` (`package.name`), if it is one.
pub fn string_at(doc: &DocumentMut, table: &str, key: &str) -> Option<String> {
    doc.get(table)?.as_table_like()?.get(key)?.as_str().map(String::from)
}

/// A dependency's value as one line of TOML, `"0.1"` or `{ path = "…" }`,
/// whether it was written inline or as a table of its own.
pub fn value_text(item: &Item) -> String {
    match item {
        Item::Value(v) => v.clone().decorated("", "").to_string(),
        Item::Table(t) => {
            let mut inline = t.clone().into_inline_table();
            inline.fmt();
            inline.to_string().trim().to_string()
        }
        Item::ArrayOfTables(a) => Value::Array(a.clone().into_array()).to_string().trim().to_string(),
        Item::None => String::new(),
    }
}

/// The 1-based line a table's header stands on in `text`, for a message;
/// the first line if none is found.
pub fn header_line(text: &str, name: &str) -> usize {
    text.lines()
        .position(|l| {
            let t = l.trim();
            t.starts_with('[') && t.trim_matches(|c| c == '[' || c == ']').trim() == name
        })
        .map_or(1, |n| n + 1)
}

/// A dependency's version requirement, `"0.1"` or `{ version = "0.1" }`;
/// `None` for a path or workspace entry without one.
pub fn dependency_version(item: &Item) -> Option<&str> {
    item.as_str().or_else(|| item.as_table_like()?.get("version")?.as_str())
}

/// Whether Cargo's version requirement `req` admits `version`, by Cargo's own
/// parser, the `semver` crate (1.0.0-rc.4). 1.0.0-rc.3 had a grammar of its
/// own, and ChatGPT's review of it found it unlike Cargo's: it accepted
/// `0.01`, `+0.1.6` and `0.*.6`, and refused `0.1.6+local`. `Err` names a
/// requirement that is not one.
pub fn requirement_allows(req: &str, version: &str) -> Result<bool, String> {
    let version = semver::Version::parse(version).map_err(|e| format!("`{version}` is not a version: {e}"))?;
    let req = semver::VersionReq::parse(req).map_err(|e| format!("`{req}` is not a version requirement: {e}"))?;
    Ok(req.matches(&version))
}

/// Whether a requirement carries build metadata, `0.1.6+local`, which Cargo
/// accepts and ignores, with a warning `hrs` repeats where cargo cannot see
/// the requirement (`hrs_std` in `Hrs.toml`).
pub fn requirement_has_metadata(req: &str) -> bool {
    req.split(',').any(|c| c.contains('+'))
}

#[cfg(test)]
mod requirement_tests {
    use super::requirement_allows as ok;

    #[test]
    fn cargo_requirements() {
        let yes = |r: &str, v: &str| assert!(ok(r, v).unwrap(), "{r} should admit {v}");
        let no = |r: &str, v: &str| assert!(!ok(r, v).unwrap(), "{r} should refuse {v}");
        yes("0.1", "0.1.6");
        no("0.1", "0.2.0");
        no("0.1.7", "0.1.6");
        yes("^0.1.6", "0.1.6");
        no("0.0.3", "0.0.4");
        yes("1.2", "1.9.0");
        no("1.2", "2.0.0");
        yes("~0.1", "0.1.6");
        no("~1.2", "1.3.0");
        yes("=0.1.6", "0.1.6");
        no("=0.1.6", "0.1.7");
        no("=99.0.0", "0.1.6");
        yes("=0.1", "0.1.6");
        yes("*", "0.1.6");
        yes("0.*", "0.1.6");
        no("1.*", "0.1.6");
        yes("0.1.*", "0.1.6");
        yes(">=0.1, <0.2", "0.1.6");
        no(">=0.2", "0.1.6");
        no(">0.1", "0.1.6");
        yes(">0.1.5", "0.1.6");
        yes("<=0.1", "0.1.6");
        no("<0.1.6", "0.1.6");
        // Pre-releases, as Cargo: only a comparator naming one admits one.
        no("1.0", "1.0.0-rc.2");
        yes("1.0.0-rc.1", "1.0.0-rc.2");
        yes("1.0.0-rc.1", "1.0.0");
        no("=1.0.0-rc.1", "1.0.0-rc.2");
        // An exact or `<=` bound on a pre-release is that pre-release: a
        // longer one sorts above it, numeric part or not.
        no("=1.0.0-rc.1", "1.0.0-rc.1.5");
        no("<=1.0.0-rc.1", "1.0.0-rc.1.5");
        yes("<=1.0.0-rc.1", "1.0.0-rc.1");
        yes("=1.0.0-rc.1", "1.0.0-rc.1");
        no("=0.1.6", "0.1.7-0");
        // ChatGPT's review of 1.0.0-rc.3, each checked against Cargo with a
        // local crate at 0.1.6: build metadata is ignored; leading zeros, a
        // leading `+` and numbers after a wildcard are not requirements.
        yes("0.1.6+local", "0.1.6");
        yes("=0.1.6+local", "0.1.6");
        assert!(ok("0.*.6", "0.1.6").is_err());
        assert!(ok("0.01", "0.1.6").is_err());
        assert!(ok("+0.1.6", "0.1.6").is_err());
        assert!(super::requirement_has_metadata(">=0.1.0+x, <0.2"));
        assert!(!super::requirement_has_metadata(">=0.1, <0.2"));
        yes("1.0.0-rc.1", "1.5.0");
        assert!(ok("display", "0.1.6").is_err());
        assert!(ok(">*", "0.1.6").is_err());
    }
}
