//! The generated Rust, laid out by rustfmt (the user's ruling, 2026-12-01).
//!
//! `hrs` owns the tokens -- it writes exactly the ones Rust needs, no
//! parentheses Rust would not keep -- and rustfmt owns the whitespace. The
//! Rust in `export/src` is what people read and what Cargo builds, so it is
//! laid out the standard way. The source map that brings rustc's messages
//! back to the Harsh lines points into the text `hrs` wrote; after rustfmt,
//! each position is carried over by matching the two texts token for token
//! (rustfmt changes no token, save a trailing comma or `;`, the braces of a
//! match arm's body, or a macro's `( )` written `[ ]`, as `vec![..]`).
//!
//! Each changed file goes through rustfmt on its own, through stdin -- so
//! rustfmt never follows a `mod` to a file it was not given -- all at once,
//! in parallel. `use` lines and `mod` declarations keep their order
//! (`reorder_imports` and `reorder_modules` off), so nothing moves. A file
//! rustfmt refuses, a missing rustfmt, or texts that do not match keep the
//! layout `hrs` wrote, as before: rustfmt is an improvement, never a
//! requirement. `HRS_NO_RUSTFMT` turns it off.

use crate::lex::{lex_rust, Token};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Lay out each generated file in `files` -- `(rust, map)` pairs -- with
/// rustfmt, and carry its source map over. Files are rewritten in place.
pub fn format_generated(files: &[(PathBuf, PathBuf)], edition: &str) {
    if files.is_empty() || std::env::var_os("HRS_NO_RUSTFMT").is_some() {
        return;
    }
    let jobs: Vec<_> = files
        .iter()
        .filter_map(|(rust, map)| {
            let text = std::fs::read_to_string(rust).ok()?;
            let child = spawn(edition).ok()?;
            Some((rust.clone(), map.clone(), text, child))
        })
        .collect();
    // Every rustfmt is running before the first is waited for.
    let mut fed = Vec::new();
    for (rust, map, text, mut child) in jobs {
        if let Some(mut stdin) = child.stdin.take() {
            let t = text.clone();
            // Written from a thread: a large file fills the pipe before
            // rustfmt has read it.
            let writer = std::thread::spawn(move || {
                let _ = stdin.write_all(t.as_bytes());
            });
            fed.push((rust, map, text, child, writer));
        }
    }
    for (rust, map, text, child, writer) in fed {
        let out = child.wait_with_output();
        let _ = writer.join();
        let Ok(out) = out else { continue };
        if !out.status.success() {
            continue;
        }
        let Ok(new) = String::from_utf8(out.stdout) else { continue };
        if new == text {
            continue;
        }
        let Some(tr) = Translation::new(&text, &new) else { continue };
        if rewrite_map(&map, &tr).is_err() {
            continue;
        }
        let _ = std::fs::write(&rust, new);
    }
}

fn spawn(edition: &str) -> std::io::Result<std::process::Child> {
    Command::new("rustfmt")
        .arg("--edition")
        .arg(edition)
        .arg("--emit")
        .arg("stdout")
        .arg("--config")
        .arg("reorder_imports=false,reorder_modules=false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// The edition the generated project's manifest names, 2021 when it names
/// none.
pub fn edition_of(manifest: &Path) -> String {
    let text = std::fs::read_to_string(manifest).unwrap_or_default();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("edition") {
            let rest = rest.trim_start();
            if let Some(v) = rest.strip_prefix('=') {
                let v = v.trim().trim_matches('"');
                if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
                    return v.to_string();
                }
            }
        }
    }
    "2021".to_string()
}

/// Offsets in the text `hrs` wrote, carried to the text rustfmt wrote.
pub struct Translation {
    /// (old start, new start, length) of each matched token, in order.
    pairs: Vec<(u32, u32, u32)>,
    old_len: u32,
    new_len: u32,
}

impl Translation {
    /// Match the two texts token for token. `None` when they differ in
    /// anything but the punctuation rustfmt may add or drop.
    pub fn new(old: &str, new: &str) -> Option<Translation> {
        let a: Vec<Token> = lex_rust(old).ok()?.into_iter().filter(|t| !t.is_comment()).collect();
        let b: Vec<Token> = lex_rust(new).ok()?.into_iter().filter(|t| !t.is_comment()).collect();
        let loose = |t: &Token| matches!(t.text.as_str(), "," | ";" | "{" | "}");
        // rustfmt writes `vec!(..)` as `vec![..]`: a macro's delimiters may
        // change between `(` and `[`.
        let same = |x: &Token, y: &Token| {
            x.text == y.text
                || (matches!(x.text.as_str(), "(" | "[") && matches!(y.text.as_str(), "(" | "["))
                || (matches!(x.text.as_str(), ")" | "]") && matches!(y.text.as_str(), ")" | "]"))
        };
        let (mut i, mut j) = (0, 0);
        let mut pairs = Vec::with_capacity(a.len());
        while i < a.len() || j < b.len() {
            match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if same(x, y) => {
                    pairs.push((x.span.lo, y.span.lo, x.span.hi - x.span.lo));
                    i += 1;
                    j += 1;
                }
                // A trailing comma or `;` dropped, a match arm's braces
                // added or removed: the one side's token has no partner.
                (Some(x), _) if loose(x) && b.get(j).map_or(true, |y| a.get(i + 1).map_or(false, |n| same(n, y))) => i += 1,
                (_, Some(y)) if loose(y) && a.get(i).map_or(true, |x| b.get(j + 1).map_or(false, |n| same(x, n))) => j += 1,
                (Some(x), _) if loose(x) => i += 1,
                (_, Some(y)) if loose(y) => j += 1,
                _ => return None,
            }
        }
        Some(Translation { pairs, old_len: old.len() as u32, new_len: new.len() as u32 })
    }

    /// Where the old offset `p` is in the new text: inside a token, at the
    /// same place in it; between tokens, at the next token's start.
    pub fn at(&self, p: u32) -> u32 {
        if p >= self.old_len {
            return self.new_len;
        }
        let k = self.pairs.partition_point(|&(lo, _, _)| lo <= p);
        if k > 0 {
            let (lo, nlo, len) = self.pairs[k - 1];
            if p < lo + len {
                return nlo + (p - lo);
            }
        }
        self.pairs.get(k).map_or(self.new_len, |&(_, nlo, _)| nlo)
    }

    /// An exclusive end: just past where its last byte went.
    pub fn end(&self, p: u32) -> u32 {
        if p == 0 {
            return self.at(0);
        }
        self.at(p - 1) + 1
    }
}

/// The map's generated spans -- the first two numbers of each entry --
/// carried over.
fn rewrite_map(map: &Path, tr: &Translation) -> Result<(), ()> {
    let raw = std::fs::read_to_string(map).map_err(|_| ())?;
    let e0 = raw.find("\"entries\":[").ok_or(())? + 11;
    let x0 = raw.find("],\"expansions\":[").ok_or(())?;
    let mut out = String::with_capacity(raw.len());
    out.push_str(&raw[..e0]);
    let entries = &raw[e0..x0];
    if !entries.is_empty() {
        for (k, item) in entries.split("],[").enumerate() {
            let inner = item.trim_start_matches('[').trim_end_matches(']');
            let mut n: Vec<u64> = inner.split(',').map(|x| x.trim().parse().map_err(|_| ())).collect::<Result<_, _>>()?;
            if n.len() == 5 {
                let lo = tr.at(n[0] as u32) as u64;
                let hi = (tr.end(n[1] as u32) as u64).max(lo);
                n[0] = lo;
                n[1] = hi;
            }
            if k > 0 {
                out.push(',');
            }
            out.push('[');
            out.push_str(&n.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
            out.push(']');
        }
    }
    out.push_str(&raw[x0..]);
    std::fs::write(map, out).map_err(|_| ())
}
