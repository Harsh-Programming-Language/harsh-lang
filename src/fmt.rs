// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `hrs fmt` -- the formatter. Design in `docs/FMT.md`.
//!
//! The formatter changes no token and, in this step, no line break: it
//! assigns a column to every physical line and re-emits the source with that
//! indentation. So `transpile(fmt(src))` is token-identical to
//! `transpile(src)` by construction, and the tests check it anyway.
//!
//! The rules it applies are the guide's "Layout style", stated once here:
//!
//! - **Unit.** Four spaces; tabs become spaces.
//! - **Block bodies** indent one unit past the construct that opened them:
//!   the statement's column when the opener starts the line, the opener's own
//!   column when it is mid-line (`let f = |x|:` indents from `|x|`;
//!   `<- map (|x|:` from `|x|`, the token after the open paren).
//! - **Closers.** A `)` or `]` first on its line stands under its anchor --
//!   the callee before the bracket, or the bracket itself.
//! - **Bracket groups.** A line inside an open `(` or `[` sits one unit past
//!   the group's anchor.
//! - **Chains.** A continuation line beginning with `<-` aligns under the
//!   first arrow of its chain.
//! - **Continuations** otherwise sit one unit past the statement's first line.
//! - **Braces** are Rust's: lines inside `{ .. }` keep their shape, shifted
//!   with the line that opened them. So do the markup lines of an HSX body.
//! - Trailing whitespace goes; the file ends with one newline.
//!
//! The structure -- which line belongs to which block -- is read from the
//! source's own indentation through `layout::lines`, the never-failing part
//! of the layout pass. The formatter never guesses at structure; it only
//! moves lines to where the structure says they go.

use crate::layout::{self, Line};
use crate::lex::{self, Tk, Token};

pub const UNIT: usize = 4;

/// Format, and report whether the formatter backed out of its own result
/// (Rule 0): `(text, backed_out)`. A backed-out file is left as written.
pub fn format_checked(src: &str) -> (String, bool) {
    // `hrs fmt` is the tool that rewrites the forms 0.11.0 refuses: it reads
    // them as 0.9 did (the user's rule: no break without its fix).
    crate::layout::with_legacy(|| format_checked_inner(src))
}

fn format_checked_inner(src: &str) -> (String, bool) {
    // A file the transpiler refuses has nothing Rule 0 can check against:
    // it is left as written, and the transpiler reports it.
    if crate::driver::transpile_str(src).is_err() {
        return (src.to_string(), false);
    }
    let dz = crate::dslzone::zones(src);
    if !dz.is_empty() {
        return format_around_bodies(src, &dz);
    }
    format_harsh_checked(src)
}

/// Format Harsh source. Returns the source unchanged on a lex error: a file
/// that does not lex has nothing to format, and the transpiler will report it.
pub fn format(src: &str) -> String {
    crate::layout::with_legacy(|| format_inner(src))
}

fn format_inner(src: &str) -> String {
    if crate::driver::transpile_str(src).is_err() {
        return src.to_string();
    }
    // A Rust macro's brace body is the macro's, not Harsh: set aside before
    // formatting and put back byte for byte (E1, 2026-09-22). The formatter
    // may move the call; it never touches what is inside the braces.
    let dz = crate::dslzone::zones(src);
    if !dz.is_empty() {
        let (out, _) = format_around_bodies(src, &dz);
        return out;
    }
    format_harsh(src)
}

/// Format a file whose bodies are set aside. The bodies' lines come back from
/// the source, line for line, so this only applies when the formatter kept
/// the file's line structure; otherwise the file is left as it is -- the
/// conservative choice Rule 0 makes too.
fn format_around_bodies(src: &str, dz: &[crate::dslzone::Zone]) -> (String, bool) {
    let work = crate::dslzone::blank_out(src, dz);
    let (out, backed) = format_harsh_checked(&work);
    let (wl, ol): (Vec<&str>, Vec<&str>) = (work.split('\n').collect(), out.split('\n').collect());
    if wl.len() != ol.len() {
        // The formatter added or removed lines: each body goes back where
        // its placeholder now stands, its lines moved with the line that
        // holds its call (0.8.1: such a file was left with its holes
        // formatted only, so a file of `rsx!` views never took the layout
        // -- seven of Docreview's). Checked whole against the source (Rule
        // 0); if a body cannot be placed, the conservative choice stays: the
        // file keeps its lines and only its holes are laid out.
        if !backed {
            if let Some(placed) = place_bodies(src, dz, &out) {
                if same_rust(&placed, src) {
                    let pz = crate::dslzone::zones(&placed);
                    return (format_holes_only(&placed, &pz), backed);
                }
                if std::env::var("HRS_FMT_DEBUG").is_ok() {
                    eprintln!("place_bodies: placed, but not the same Rust\n{placed}");
                }
            }
        }
        return (format_holes_only(src, dz), backed);
    }
    let sl: Vec<&str> = src.split('\n').collect();
    let line_of = |at: usize| src[..at].matches('\n').count();
    let mut lines: Vec<String> = ol.iter().map(|l| l.to_string()).collect();
    let mut holes = lines.clone();
    let norm = crate::dslzone::normalize_holes;
    for (n, z) in dz.iter().enumerate() {
        let (first, last) = (line_of(z.open), line_of(z.close));
        let ph = format!("{{/*Z{n}*/}}");
        let Some(at) = lines[first].find(&ph) else { return (src.to_string(), backed) };
        // The first line: the formatter's text up to the call, the source's
        // from the body's `{` to the end of that line.
        let col = z.open - src[..z.open].rfind('\n').map_or(0, |k| k + 1);
        let tail = &sl[first][col..];
        // The body normalised whole, its lines together (H11).
        let body: Vec<String> = norm(&std::iter::once(tail).chain(sl[(first + 1)..=last].iter().copied()).collect::<Vec<_>>().join("\n"))
            .split('\n')
            .map(|l| l.to_string())
            .collect();
        holes[first] = format!("{}{}", &lines[first][..at], body[0]);
        lines[first] = format!("{}{}", &lines[first][..at], tail);
        for k in (first + 1)..=last {
            lines[k] = sl[k].to_string();
            holes[k] = body[k - first].clone();
        }
    }
    // B7 (a): the holes' marks with one space inside (the user, 2026-09-25),
    // none between a mark and the DSL's brace (2026-10-04); B2: the holes in
    // layout #3, the code starting on the `@:` line and `:@` ending the last
    // (2026-10-04). Kept only when the Rust is the same, token for token --
    // Rule 0.
    let holes = hole_layout(holes.iter().map(|l| tight_hole_braces(l)).collect());
    let plain = lines.join("\n");
    let spaced = holes.join("\n");
    if spaced != plain && ((rust_tokens(&spaced).is_some() && rust_tokens(&spaced) == rust_tokens(&plain)) || same_rust(&spaced, &plain)) {
        return (spaced, backed);
    }
    (plain, backed)
}

/// The formatted text with each body put back where its placeholder now
/// stands: the call's line takes the source's text from the body's `{` on,
/// and the body's later lines follow it, moved right or left by as much as
/// the call's line moved. `None` when a placeholder or the blank lines that
/// held its body's shape are not found where they must be.
fn place_bodies(src: &str, dz: &[crate::dslzone::Zone], formatted: &str) -> Option<String> {
    let sl: Vec<&str> = src.split('\n').collect();
    let mut ol: Vec<String> = formatted.split('\n').map(|l| l.to_string()).collect();
    let line_of = |at: usize| src[..at].matches('\n').count();
    let indent = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let mut from = 0usize;
    for (n, z) in dz.iter().enumerate() {
        let (first, last) = (line_of(z.open), line_of(z.close));
        let ph = format!("{{/*Z{n}*/}}");
        let j = (from..ol.len()).find(|&k| ol[k].contains(&ph))?;
        let span = last - first;
        // A body that ends the file: the blank lines that held its shape
        // were trimmed with the file's end.
        while j + span >= ol.len() && ol[(j + 1)..].iter().all(|l| l.trim().is_empty()) {
            ol.push(String::new());
        }
        if !((j + 1)..=(j + span)).all(|k| ol[k].trim().is_empty()) {
            if std::env::var("HRS_FMT_DEBUG").is_ok() {
                eprintln!("place_bodies: zone {n} (source line {}): its blank lines are not beneath it", first + 1);
            }
            return None;
        }
        let at = ol[j].find(&ph)?;
        let col = z.open - src[..z.open].rfind('\n').map_or(0, |k| k + 1);
        let delta = indent(&ol[j]) as isize - indent(sl[first]) as isize;
        let rest = &ol[j][(at + ph.len())..];
        if !rest.trim().is_empty() && span > 0 {
            return None;
        }
        let tail_end = if span == 0 { format!("{}{}", &sl[first][col..(col + (z.close - z.open + 1))], rest) } else { sl[first][col..].to_string() };
        ol[j] = format!("{}{}", &ol[j][..at], tail_end);
        for k in 1..=span {
            let line = sl[first + k];
            let ind = indent(line) as isize;
            ol[j + k] = if line.trim().is_empty() {
                line.to_string()
            } else if delta >= 0 || ind + delta >= 0 {
                format!("{}{}", " ".repeat((ind + delta) as usize), line.trim_start_matches(' '))
            } else {
                return None;
            };
        }
        from = j + span + 1;
    }
    let mut placed = ol.join("\n");
    // The file's last newline, where a body ends the file.
    if src.ends_with('\n') && !placed.ends_with('\n') {
        placed.push('\n');
    }
    Some(placed)
}

/// Only the holes, in a file left otherwise as written: the bodies' lines
/// normalised (B7) and laid out (#3), kept when the Rust is unchanged.
fn format_holes_only(src: &str, dz: &[crate::dslzone::Zone]) -> String {
    let sl: Vec<String> = src.split('\n').map(|l| l.to_string()).collect();
    let line_of = |at: usize| src[..at].matches('\n').count();
    let mut holes = sl.clone();
    for z in dz {
        let (first, last) = (line_of(z.open), line_of(z.close));
        let col = z.open - src[..z.open].rfind('\n').map_or(0, |k| k + 1);
        let text = std::iter::once(&sl[first][col..]).chain(sl[(first + 1)..=last].iter().map(|l| l.as_str())).collect::<Vec<_>>().join("\n");
        let body: Vec<String> = crate::dslzone::normalize_holes(&text).split('\n').map(|l| l.to_string()).collect();
        holes[first] = format!("{}{}", &sl[first][..col], body[0]);
        for k in (first + 1)..=last {
            holes[k] = body[k - first].clone();
        }
    }
    let holes = hole_layout(holes.iter().map(|l| tight_hole_braces(l)).collect());
    let spaced = holes.join("\n");
    if spaced != src && same_rust(&spaced, src) {
        return spaced;
    }
    src.to_string()
}

/// Rule 0 for a file with DSL bodies, which `rust_tokens` cannot read: both
/// versions transpiled, compared token for token (comments aside).
fn same_rust(a: &str, b: &str) -> bool {
    // Token for token, so a space inside a string is a difference: compared
    // with the whitespace stripped, `"{n():>4}"` and `"{n(): >4}"` were the
    // same, and a changed format spec passed Rule 0 (found 2026-10-12).
    let t = |s: &str| crate::driver::transpile_str(s).ok().and_then(|r| crate::lex::lex_rust(&r).ok()).map(|v| v.into_iter().filter(|t| !t.is_comment()).map(|t| t.text).collect::<Vec<String>>());
    // An arm's body moved under its `=>` is the same arm, as `rust_tokens`
    // counts it (0.8.1: a file with DSL bodies was refused for it).
    match (t(a), t(b)) {
        (Some(x), Some(y)) => x == y || bare_arms(x) == bare_arms(y),
        _ => false,
    }
}

/// B7: no space between a hole's marks and braces that enclose exactly that
/// hole, `{ @: x :@ }` -> `{@: x :@}`. A brace that is the DSL's own --
/// `sql! { WHERE id = @: count :@ }`, whose `}` closes `sql!` -- is left.
fn tight_hole_braces(l: &str) -> String {
    let mut out = l.to_string();
    let mut from = 0;
    while let Some(p) = out[from..].find("{ @:").map(|p| p + from) {
        let Some(c) = out[(p + 4)..].find(":@").map(|c| c + p + 4) else { break };
        let rest = &out[(c + 2)..];
        let sp = rest.len() - rest.trim_start_matches(' ').len();
        if rest[sp..].starts_with('}') && sp > 0 {
            out.replace_range((c + 2)..(c + 2 + sp), "");
            out.replace_range((p + 1)..(p + 2), "");
        }
        from = p + 2;
    }
    out
}

/// Layout #3 for holes (the user, 2026-10-04): a `@:` that ends its line takes
/// up the code from the next line, every line beneath moving by the same
/// amount so its alignment holds; a `:@` alone on its line joins the end of
/// the last code line -- unless that line ends in a `//` comment, which would
/// swallow it.
fn hole_layout(mut lines: Vec<String>) -> Vec<String> {
    let ind = |l: &str| l.len() - l.trim_start().len();
    let mut k = 0;
    while k < lines.len() {
        let t = lines[k].trim_end().to_string();
        if t.ends_with("@:") && !t.ends_with("@@:") {
            // The next non-blank line is the code's first.
            let Some(n) = ((k + 1)..lines.len()).find(|&j| !lines[j].trim().is_empty()) else { break };
            if lines[n].trim_start().starts_with(":@") {
                k += 1;
                continue;
            }
            let new_col = t.len() + 1;
            let old_col = ind(&lines[n]);
            let delta = new_col as isize - old_col as isize;
            let joined = format!("{t} {}", lines[n].trim_start());
            // Shift the lines up to the closing mark.
            let mut j = n + 1;
            while j < lines.len() {
                let l = lines[j].clone();
                if l.trim().is_empty() {
                    j += 1;
                    continue;
                }
                let c = ind(&l) as isize + delta;
                if c < 0 || l.trim_start().starts_with(":@") {
                    break;
                }
                lines[j] = format!("{}{}", " ".repeat(c as usize), l.trim_start());
                if l.contains(":@") {
                    break;
                }
                j += 1;
            }
            lines[k] = joined;
            lines.drain((k + 1)..=n);
        }
        k += 1;
    }
    // A `:@` alone on its line joins the code above it.
    let mut k = 1;
    while k < lines.len() {
        let t = lines[k].trim().to_string();
        if t.starts_with(":@") {
            let Some(p) = (0..k).rev().find(|&j| !lines[j].trim().is_empty()) else { k += 1; continue };
            let prev = lines[p].trim_end().to_string();
            let ends_in_comment = prev.contains("//") && !prev.contains("\"");
            if !prev.trim_end().ends_with("@:") && !ends_in_comment {
                lines[p] = format!("{prev} {t}");
                lines.drain((p + 1)..=k);
                k = p + 1;
                continue;
            }
        }
        k += 1;
    }
    lines
}

fn format_harsh(src: &str) -> String {
    let (out, _) = format_harsh_checked(src);
    out
}

/// `format_harsh`, and whether Rule 0 refused the result (S4, 2026-10-05).
fn format_harsh_checked(src: &str) -> (String, bool) {
    // To a fixed point: a pass places a line by the columns it knows, and an
    // indent the next pass learns -- a closure's body set under its `(` --
    // can make a line it measured short a long one (H16, found formatting
    // Docreview twice, 2026-10-12: the second run changed what the first had
    // written). Each pass is checked against the one before (Rule 0), so the
    // result is the same Rust as the source; a pass that backs out ends the
    // loop with what was already good.
    let (mut cur, backed) = format_harsh_once(src);
    if backed {
        return (cur, true);
    }
    for _ in 0..3 {
        let (next, b) = format_harsh_once(&cur);
        if b || next == cur {
            break;
        }
        cur = next;
    }
    (cur, false)
}

fn format_harsh_once(src: &str) -> (String, bool) {
    // Two passes: re-break (adds line breaks, never joins), then indent.
    let broken = rebreak(&use_groups(&attach_openers(&if_value_own_line(&inline_if_split(&split_long_collections(src))))));
    if std::env::var("HRS_FMT_DEBUG").is_ok() {
        eprintln!("--- rebroken ---\n{broken}--- end ---");
    }
    let Ok(toks) = lex::lex(&broken) else { return (src.to_string(), false) };
    let lines = layout::lines(toks);
    let plan = plan(&broken, &lines);
    let out = emit(&broken, &plan);
    // Rule 0, enforced: the formatted source must transpile to the same
    // Rust, token for token. A formatter that reads structure from
    // indentation can misread a shape it has not met; when it does, the
    // file is left as it was rather than changed in meaning.
    if std::env::var("HRS_FMT_DEBUG").is_ok() {
        eprintln!("--- planned ---\n{out}--- end ---");
    }
    // `hrs fmt` formats and never adds or removes a token (the user's
    // ruling, 2026-12-02): `ctor_bare` (which dropped `Some (&1)`'s
    // parentheses) and `empty_item_bodies` (which added `\ ()`) are retired.
    let out = amp_layout(&bracket_spaces(&join_closers(&out)));
    match (rust_tokens(src), rust_tokens(&out)) {
        (Some(a), Some(b)) if a == b => (out, false),
        (None, _) => (out, false),
        _ => (src.to_string(), true),
    }
}

/// The transpiled Rust's tokens, comments dropped; `None` when the source
/// does not transpile.
fn rust_tokens(src: &str) -> Option<Vec<String>> {
    // As the transpiler reads it: an empty item body `\ ()` is `{}`.
    let src = &crate::ranges::empty_item_bodies(src);
    let toks = lex::lex(src).ok()?;
    let nodes = layout::build(toks).ok()?;
    let mut em = crate::emit::Emitter::new(src);
    em.program(&nodes);
    // As the driver writes it: parens Rust does not need are dropped.
    let mut text = em.out.clone();
    crate::ranges::drop_unneeded_parens(&mut text, &mut []);
    let rust = lex::lex_rust(&text).ok()?;
    let toks: Vec<String> = rust.into_iter().filter(|t| !t.is_comment()).map(|t| t.text).collect();
    // A comma right before `}` or `]` means nothing to Rust: a literal on one
    // line is written `{ a: 1, b: 2, }` and laid out vertical `{ a: 1, b: 2
    // }`. Before `)` it can (`(x,)`), and stays.
    let mut toks = bare_arms(toks);
    let mut k = 0;
    while k + 1 < toks.len() {
        if toks[k] == "," && (toks[k + 1] == "}" || toks[k + 1] == "]") {
            toks.remove(k);
        } else {
            k += 1;
        }
    }
    Some(toks)
}

/// A match arm whose body is a block holding one expression -- no `;`, no
/// `let` inside -- compares as the same arm written bare: `p => { e }` and
/// `p => e,` are one arm. The formatter puts a long arm's body on the line
/// after its `=>` (the user's rule, 2026-09-29), which the transpiler writes
/// as a block; Rule 0 must not see a difference there.
#[doc(hidden)]
pub fn bare_arms(toks: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == "=>" && i + 1 < toks.len() && toks[i + 1] == "{" {
            // The matching `}`, and whether the block holds statements.
            let mut d = 0i32;
            let mut close = None;
            let mut stmt = false;
            for (k, t) in toks.iter().enumerate().skip(i + 1) {
                match t.as_str() {
                    "{" | "(" | "[" => d += 1,
                    "}" | ")" | "]" => {
                        d -= 1;
                        if d == 0 {
                            close = Some(k);
                            break;
                        }
                    }
                    ";" | "let" if d == 1 => stmt = true,
                    _ => {}
                }
            }
            if let (Some(c), false) = (close, stmt) {
                out.push("=>".into());
                out.extend(toks[(i + 2)..c].iter().cloned());
                // A bare arm is followed by `,` unless the match ends.
                if !matches!(toks.get(c + 1).map(String::as_str), Some(",") | Some("}")) {
                    out.push(",".into());
                }
                i = c + 1;
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

/// Step 4 of `docs/FMT.md`: the line breaks the style asks for, added where
/// the source lacks them. Nothing is ever joined, and no token changes.
///
/// - **Break after `=`** when what follows on the same line is a group that
///   stays open past the line (`let row = vec! [` → `let row =` / `vec! [`)
///   or a chain that begins on the `=` line and continues for two or more
///   links (`let s = xs <- iter$` / `<- map …` / `<- collect$` → `let s =` /
///   `xs <- iter$` / …): `=` ends its line in chains. A receiver with a single
///   continuation link stays with its `=`, as the Book writes it.
/// - **Break after `=` before a block literal**: `let u = User\` with the
///   fields beneath becomes `let u =` / `User\` / the fields, so the fields
///   sit one unit past the literal's own column (the user's rule).
/// - **A paren block's closure prototype on its own line**: `<- map (|x|:`
///   with the body beneath and the `)` on its own line becomes `<- map (` /
///   `|x|:`. The compact form, whose `)` ends the body's last line, is kept.
/// - **Never mixed**: in a vertical chain, a line carrying two links is
///   split so every link after the first stands on its own line.
///
/// Chains of three links or more go vertical whatever their width; so do
/// inline lists of three items or more and `if` chains of three clauses or
/// more (the user's rules, 2026-09-29). A call goes vertical when long
/// arguments make it long, after first moving to a fresh line.
fn rebreak(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let all = toks.clone();
    let lines = layout::lines(toks);
    // Byte offset of every token that must start a new line, with the
    // indentation to give it (the indent pass fixes the exact column).
    let mut breaks: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    // After a break moves part of a logical line, the line's later physical
    // lines shift by the same amount, so what is inside braces keeps its
    // shape relative to the line that opened it. Keyed by the offset of the
    // logical line's first token: (from offset, shift).
    let mut shifts: Vec<(u32, u32, isize)> = Vec::new();
    // Offsets of tokens whose preceding line break is removed: a short
    // vertical chain of one or two links joined onto its receiver's line.
    let mut joins: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // Offsets of tokens dropped: the commas of an inline list made vertical,
    // where the newline separates the items (the Rust is the same; Rule 0
    // checks it).
    let mut drops: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for (li, l) in lines.iter().enumerate() {
        if l.toks.is_empty() {
            continue;
        }
        let t = &l.toks;
        let cont = l.indent + UNIT;
        // Where an earlier break moved this line's block, the columns the
        // rules below set are counted from the line's new place.
        let sh: isize = t.first().map_or(0, |f| shifts.iter().filter(|&&(from, to, _)| f.span.lo > from && f.span.lo <= to).map(|&(_, _, d)| d).sum());
        // Every break below is placed from here: the line's continuation
        // column *after* any earlier move of its block (S4, 2026-10-05: a
        // chain broken inside a moved `let x = match` block was placed from
        // the old column, and the result failed Rule 0 silently).
        let cont_s = (cont as isize + sh).max(0) as usize;
        // A moved part of a header moves its whole block: every following
        // line deeper than the header (body, `else`, the `)` tail).
        let last_hi = {
            let mut hi = t.last().map_or(0, |x| x.span.hi);
            if layout::opens(t).is_some() {
                for n in &lines[(li + 1)..] {
                    if n.toks.is_empty() {
                        continue;
                    }
                    // An `else` at the header's column answers its `if`; one
                    // to its left answers an outer `if`, and ends the block.
                    let is_else = n.toks.first().map_or(false, |x| x.is_kw("else"));
                    if !n.tail_of_block && (n.indent < l.indent || (n.indent == l.indent && !is_else)) {
                        break;
                    }
                    hi = n.toks.last().map_or(hi, |x| x.span.hi).max(hi);
                }
            }
            hi
        };
        // Each break shifts what follows it up to the next break of the
        // same logical line (or the block's end): ranges do not overlap, so
        // several breaks on one line do not compound.
        let mut noted: Vec<(u32, isize)> = Vec::new();
        // The user's rule (2026-09-21): the formatter never adds or removes a
        // line break inside a `~` call's stream. The stream's syntax belongs
        // to the DSL, and for `m~` a line break *is* syntax -- a row.
        let streams = tilde_streams(t);
        // An inline `if c: a else: b` is the author's line: no chain or
        // argument list inside it is broken (H16, Docreview 2026-10-12: a
        // value moved to the next line left `else:` behind it, which is not
        // Harsh, and a chain broken at its `<-` mixed the condition and the
        // two values on one column).
        let inline_if: Option<usize> = (0..t.len())
            .find(|&k| {
                t[k].is_kw("else")
                    && depth_at(t, k) == 0
                    && t.get(k + 1).map_or(false, |x| x.kind == Tk::Colon)
                    && ((k + 2)..t.len()).any(|j| !t[j].is_comment())
            })
            .and_then(|e| (0..e).rev().find(|&k| t[k].is_kw("if") && depth_at(t, k) == 0));
        let in_inline_if = |k: usize| inline_if.map_or(false, |f| k >= f);
        // An inline literal of three items or more goes vertical below (the
        // list rule): its items get lines of their own, so a chain or an
        // argument list inside one is not judged by the width of the line
        // the literal was written on (H16, Docreview 2026-10-12: `detail =
        // line <- detail <- clone$` in a long `LogLine\ …` broke at its `<-`,
        // a continuation the field's line could not hold).
        let listed_from: Option<usize> = {
            let bs: Vec<usize> = (0..t.len()).filter(|&k| t[k].kind == Tk::Backslash && depth_at(t, k) == 0).collect();
            match bs.as_slice() {
                [b] => {
                    let commas = ((b + 1)..t.len()).filter(|&k| t[k].kind == Tk::Comma && depth_at(t, k) == 0).count();
                    let one_line = ((b + 1)..t.len()).all(|k| t[k].line_start.is_none());
                    (commas >= 2 && one_line).then_some(*b)
                }
                _ => None,
            }
        };
        let in_list = |k: usize| listed_from.map_or(false, |b| k > b);
        let listed_heads = argument_heads(t, layout::opens(t).is_some());
        // A block value -- `let r = match v <- a <- b\` -- moves after its
        // `=` (the break below): a chain in its first line is measured from
        // there, as it will stand, not from the binding's start (H16: it was
        // broken on the first run and joined on the second).
        let moving_value: Option<usize> = top_level_eq(t)
            .filter(|&eq| !(0..eq).any(|k| t[k].kind == Tk::Backslash && depth_at(t, k) == 0))
            .and_then(|eq| ((eq + 1)..t.len()).find(|&i| !t[i].is_comment()))
            .filter(|&first| t[first].line_start.is_none())
            .filter(|_| layout::opens(t).is_some() && (0..t.len()).rev().find(|&i| !t[i].is_comment()).map_or(false, |i| t[i].kind == Tk::Backslash));
        let mut note = |tok: &Token, ind: usize, breaks: &mut std::collections::HashMap<u32, usize>| {
            if breaks.contains_key(&tok.span.lo) || in_stream(&streams, tok) {
                return;
            }
            breaks.insert(tok.span.lo, ind);
            let line_ind = (0..t.len()).rev().find(|&k| t[k].span.lo <= tok.span.lo && t[k].line_start.is_some()).and_then(|k| t[k].line_start).unwrap_or(l.indent);
            noted.push((tok.span.lo, ind as isize - line_ind as isize));
        };
        // A literal argument whose fields, one unit past its name, would
        // pass `CHAIN_WIDTH`: its `(` goes to the next line, one unit past
        // the callee, and the literal with it (the user's ruling,
        // 2026-10-13, for a long method name).
        if let Some(o) = literal_argument(t).filter(|&o| t[o].line_start.is_none() && !in_inline_if(o)) {
            let starts = line_starts(src);
            let ls = (0..o).rev().find(|&k| t[k].line_start.is_some()).unwrap_or(0);
            let head_col = (orig_col(&t[o + 1], &starts) as isize - orig_col(&t[ls], &starts) as isize + l.indent as isize + sh).max(0) as usize;
            let after = t.last().map_or(0, |x| x.span.hi as usize);
            let body: Vec<&str> = src[after..(last_hi as usize).min(src.len())].lines().skip(1).filter(|x| !x.trim().is_empty()).collect();
            // The `)` on a line of its own is not a field; a comment line
            // is not measured.
            let closer_alone = body.last().map_or(false, |x| x.trim_start().starts_with(')'));
            let fields: Vec<&str> = body[..(body.len() - usize::from(closer_alone))]
                .iter()
                .copied()
                .filter(|x| !x.trim_start().starts_with("//"))
                .collect();
            let base = fields.iter().map(|x| x.len() - x.trim_start().len()).min().unwrap_or(0);
            let widest = fields.iter().map(|x| x.trim_end().len().saturating_sub(base)).max().unwrap_or(0);
            // Moved only for a callee long enough that moving gains room --
            // "a very long method name" (the user's ruling, 2026-10-13); after
            // a short one (`wrap (Card\`) it would gain a column or two and
            // the fields still not fit (the recursion check, 2026-11-30, c07).
            let gains = head_col.saturating_sub(cont_s + 1) >= 2 * UNIT;
            if head_col + UNIT + widest > CHAIN_WIDTH && gains {
                note(&t[o], cont_s, &mut breaks);
                // Still past it from beneath a long callee after a long
                // receiver: the link goes to its own line too, one unit past
                // the receiver, and the literal one unit past the method.
                let callee = anchor_index(t, o);
                let callee_col = (orig_col(&t[callee], &starts) as isize - orig_col(&t[ls], &starts) as isize + l.indent as isize + sh).max(0) as usize;
                // Only the chain's one link: a longer chain has the chain
                // rules of its own.
                let one_link = callee > 0
                    && t[callee - 1].kind == Tk::LArrow
                    && t[callee - 1].line_start.is_none()
                    && !(0..(callee - 1)).any(|k| t[k].kind == Tk::LArrow && depth_at(t, k) == depth_at(t, callee - 1))
                    // After a long receiver only (his example): beside a
                    // short one, a link on its own line gains a column or two.
                    && receiver_is_long(t, callee - 1);
                if callee_col + UNIT + 1 + UNIT + widest > CHAIN_WIDTH && one_link {
                    note(&t[callee - 1], cont_s, &mut breaks);
                }
            }
        }
        // Chains. A chain is a run of arrows each applied to the result of
        // the one before: `receiver <- lock$ <- unwrap$ <- recv$`. The arrows
        // of `self <- width > other <- width` belong to two operands and are
        // two chains of one link each. Three or more links: vertical, every
        // link after the first on its own line. One or two: one line, unless
        // that line's code would pass `CHAIN_WIDTH` columns.
        // The `)` tail of a paren block continues its header's chain: its
        // links count with the header's (`tail_links` below), and when the
        // whole is vertical every tail link goes on its own line -- the `)`
        // is no receiver.
        for run in chain_runs(t) {
            let first = run[0];
            let rest = &run[1..];
            // The receiver's line: the physical line holding the token
            // before the first arrow.
            let receiver_line = (0..first).rev().find(|&k| t[k].line_start.is_some()).unwrap_or(0);
            let end = chain_end(t, *run.last().unwrap());
            // A chain in operator context -- `a <- x > b <- y` -- is an
            // operand, not a statement's chain: its shape is the author's.
            if !chain_starts_expression(t, first) || in_inline_if(first) || in_list(first) {
                continue;
            }
            // A paren block's header: the chain goes on after the `)` in
            // the tail line, so its links count here.
            // (A block opened inside the group counts: `<- map (|x|:`, the
            // literal of `<- map (|c| Dtc\` -- the nested-chains rule, the
            // user's, 2026-11-29.)
            let opens_in_group = t.iter().rev().find(|x| !x.is_comment()).map_or(false, |x| matches!(x.kind, Tk::Colon | Tk::Backslash));
            let tail_links = if (layout::opens(t).is_some() || opens_in_group) && innermost_open(t, t.len()).is_some() {
                // The tail opens with the `)` that closes this group: its
                // links sit at depth -1 of its own count, or 0 when the `)`
                // ended the body's last line.
                lines[(li + 1)..].iter().find(|x| x.tail_of_block).map_or(0, |x| x.toks.iter().enumerate().filter(|(k, y)| y.kind == Tk::LArrow && depth_at(&x.toks, *k) <= 0).count())
            } else if l.tail_of_block {
                // A tail line's chain continues its header's: the header's
                // links count here, so `) <- fallback .. <- with_state ..`
                // after `x <- leptos_routes (` is three links -- vertical.
                lines[..li]
                    .iter()
                    .rev()
                    .find(|x| x.indent <= l.indent && !x.tail_of_block && layout::opens(&x.toks).is_some())
                    .map_or(0, |x| x.toks.iter().enumerate().filter(|(k, y)| y.kind == Tk::LArrow && depth_at(&x.toks, *k) == 0).count())
            } else {
                0
            };
            // The receiver decides where the first link goes: it stays on
            // the receiver's line when the arrow sits within `LINK_ALIGN`
            // columns of that line's start (the links then align under it);
            // past that, the receiver stands alone and the first link goes
            // down with the rest, one unit in.
            let recv = receiver_start(t, first);
            let receiver_long = span_width(src, t, recv, first) > LINK_ALIGN;
            if run.len() + tail_links >= 3 {
                for &a in rest {
                    if t[a].line_start.is_none() {
                        breaks.insert(t[a].span.lo, cont_s);
                    }
                }
                if (receiver_long || l.tail_of_block) && t[first].line_start.is_none() {
                    breaks.insert(t[first].span.lo, cont_s);
                }
                continue;
            }
            // One or two links: one line when the code fits in
            // `CHAIN_WIDTH`, every link on its own line when it does not.
            // A chain that is the value of a `=` is measured on its own
            // line first: `let x = a <- b <- c` too long as one line breaks
            // after `=` and keeps the chain horizontal if it then fits.
            // One link: unchanged, whatever the length (rule 1 of the
            // user's algorithm) -- neither broken nor moved after its `=`.
            if run.len() + tail_links == 1 {
                continue;
            }
            // A binding's `=`, never a field's: after a literal's `\` every
            // `=` is a field's (H16, Docreview 2026-10-12: `LogLine\ action =
            // action, detail = line <- detail <- clone$, ..` broke after
            // `detail =`, and the field's value fell out of the literal).
            // A chain after a call whose arguments are listed beneath it --
            // `record` / `(a)` / `(b)` / `<- await` / `<- map_err e` -- is
            // the call's: its links stay beneath it, never joined onto the
            // last argument's line, where they would read as that
            // argument's (H16, found formatting Docreview twice, 2026-10-12:
            // the second run joined what the first had broken).
            let after_listed = depth_at(t, first) == 0
                && t[first].line_start.is_some()
                && listed_heads.contains_key(&receiver_line);
            if after_listed {
                continue;
            }
            let eq_before = recv > 0
                && t[recv - 1].kind == Tk::Eq
                && t[recv].line_start.is_none()
                && !(0..(recv - 1)).any(|k| t[k].kind == Tk::Backslash && depth_at(t, k) == 0);
            let whole = joined_width(src, t, receiver_line, end);
            // The value a binding's `=` holds, when the chain is in its first
            // line: `let r = Literal\ a, b = x <- f$ <- g$`. Too long where it
            // stands, it moves after its `=` (as a receiver right after the
            // `=` does), and the chain is measured where it will stand (H16:
            // measured from `let`, it was broken on one run and joined on the
            // next).
            let value_start = moving_value.or_else(|| {
                top_level_eq(t)
                    .filter(|&eq| !(0..eq).any(|k| t[k].kind == Tk::Backslash && depth_at(t, k) == 0))
                    .and_then(|eq| ((eq + 1)..t.len()).find(|&i| !t[i].is_comment()))
                    .filter(|&v| t[v].line_start.is_none())
            });
            let value_start = value_start.filter(|&v| !eq_before && v < recv && (v..first).all(|k| t[k].line_start.is_none()));
            let own = if eq_before {
                cont_s + span_width(src, t, recv, end)
            } else if let Some(v) = value_start {
                cont_s + span_width(src, t, v, end)
            } else {
                whole
            };
            if own > CHAIN_WIDTH {
                for &a in rest {
                    if t[a].line_start.is_none() {
                        breaks.insert(t[a].span.lo, cont_s);
                    }
                }
                if receiver_long && t[first].line_start.is_none() {
                    breaks.insert(t[first].span.lo, cont_s);
                }
                if eq_before {
                    note(&t[recv], cont_s, &mut breaks);
                } else if let Some(v) = value_start {
                    note(&t[v], cont_s, &mut breaks);
                }
            } else if joinable(t, receiver_line, end) {
                if eq_before && whole > CHAIN_WIDTH {
                    note(&t[recv], cont_s, &mut breaks);
                } else if let Some(v) = value_start.filter(|_| whole > CHAIN_WIDTH) {
                    note(&t[v], cont_s, &mut breaks);
                }
                for &a in &run {
                    if t[a].line_start.is_some() && !in_stream(&streams, &t[a]) {
                        joins.insert(t[a].span.lo);
                    }
                }
            }
        }
        // Rule 3, recursion: a chain inside a group -- `map (|x| x <- a$ <-
        // b$ <- c$)` -- is judged by the same count from its own line's
        // start. Every matched group at any depth is walked from the token
        // after its `(`; three or more links go vertical.
        {
            let mut i = 0;
            while i < t.len() {
                if t[i].kind == Tk::Open('(') && !in_inline_if(i) {
                    if let Some(c) = matching_close_from(t, i) {
                        let inner = &t[(i + 1)..c];
                        for run in chain_runs(inner) {
                            let run: Vec<usize> = run.iter().map(|&k| k + i + 1).collect();
                            if run.len() >= 3 && chain_starts_expression(t, run[0]) {
                                let recv = receiver_start(t, run[0]);
                                let receiver_long = span_width(src, t, recv, run[0]) > LINK_ALIGN;
                                for (n, &a) in run.iter().enumerate() {
                                    if t[a].line_start.is_none() && (n > 0 || receiver_long) {
                                        breaks.insert(t[a].span.lo, cont_s + UNIT);
                                    }
                                }
                            }
                        }
                    }
                }
                i += 1;
            }
        }
        // Arguments beneath the callee (the user's rule, 2026-09-10): an
        // application whose line would pass `CHAIN_WIDTH`, or one of whose
        // arguments is a block (`(do:`, `(|x|:`), puts every argument on
        // its own line -- all or none, never a staircase. Applied to every
        // application in the line, outermost first; the columns are the
        // indent pass's (one unit past the callee).
        {
            let heads = argument_heads(t, layout::opens(t).is_some());
            // Group argument starts by head, in token order.
            let mut by_head: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
            for (&a, &h) in &heads {
                by_head.entry(h).or_default().push(a);
            }
            // Where an argument start moved to, so an application inside a
            // moved argument is measured from its new column, not its old.
            let mut moved: Vec<(usize, usize, usize)> = Vec::new(); // (arg start, arg end, new col)
            for (h, mut args) in by_head {
                args.sort_unstable();
                // One argument has nothing to list: it stays with its callee.
                if args.len() < 2 {
                    continue;
                }
                let already = args.iter().all(|&a| t[a].line_start.is_some() || breaks.contains_key(&t[a].span.lo));
                if already || in_inline_if(h) || in_list(h) {
                    continue;
                }
                // The extent: from the head to the end of the last argument's atom.
                let last_start = *args.last().unwrap();
                let last_end = extent_end(t, last_start);
                // A block argument: an open paren whose contents open a block
                // (`(do:`, `(|x|:`) -- the `(` is unmatched within the line.
                // (A lone block argument -- `map (|x|:` -- is the paren
                // block's own shape, the prototype rule's; with a second
                // argument beside it, all go beneath.)
                let has_block = args.len() >= 2 && args.iter().any(|&a| t[a].kind == Tk::Open('(') && matching_close_from(t, a).is_none());
                // A method applied in a chain of one link -- `message <-
                // subject (first_long) (second_long)` -- is measured, moved
                // and listed from its chain's start, the receiver: the chain
                // is never broken (rule 1). When its line is too long, it
                // moves after its `=` and its arguments go beneath the
                // method, one unit past it, as beneath any callee -- both
                // at once (the user's ruling, 2026-10-12, H9). A longer
                // chain's links are the chain rule's.
                let callee = h;
                let prev = (0..h).rev().find(|&k| !t[k].is_comment());
                let one_link = prev.filter(|&p| t[p].kind == Tk::LArrow && depth_at(t, p) == 0).filter(|&p| chain_runs(t).iter().any(|r| r.len() == 1 && r[0] == p) && chain_starts_expression(t, p));
                let h = match one_link {
                    Some(p) => receiver_start(t, p),
                    None => h,
                };
                // From the callee's new column: where an earlier break moved
                // this line's block (`let next =` / `match mode\` moved after
                // its `=`), the line's own shift counts (H16, Docreview
                // 2026-10-12: the arguments kept the old column, the
                // callee's new one, and became statements of their own).
                let head_col = match moved.iter().rev().find(|&&(a, e, _)| a <= h && h < e) {
                    Some(&(a, _, new)) => new + orig_col_of(src, t, h).saturating_sub(orig_col_of(src, t, a)),
                    None => (orig_col_of(src, t, h) as isize + sh).max(0) as usize,
                };
                let width = head_col + span_width(src, t, h, last_end);
                // The user's rule (2026-09-29): a call goes vertical when it is
                // long because of long arguments, not because of their number
                // -- a row of short ones stays on its line.
                // A string is a template, not what makes a call hard to
                // read: `println! "{} {} {} {}" a b c d` is a row of short
                // arguments.
                let longest = args.iter().filter(|&&a| t[a].kind != Tk::Str).map(|&a| span_width(src, t, a, extent_end(t, a))).max().unwrap_or(0);
                // But a template long in its own right -- half the line or
                // more, a sentence rather than a row of `{}` -- is a long
                // argument: "the string is an argument too" (the user's ruling
                // of 2026-11-30, F1; the recursion check, c05). Many short
                // arguments still keep their line (the rule of 2026-09-29).
                let template = args.iter().filter(|&&a| t[a].kind == Tk::Str).map(|&a| span_width(src, t, a, extent_end(t, a))).max().unwrap_or(0);
                if !(has_block || (width > CHAIN_WIDTH && (longest >= LONG_ARG || template >= CHAIN_WIDTH / 2))) {
                    continue;
                }
                let mut head_col = head_col;
                if !has_block {
                    // Never deep: a callee after `=>`, `=` or a block's `:`
                    // moves to a fresh line one unit in first, and its
                    // arguments go beneath only if it is still too long; a
                    // callee anywhere else not at a line's start (inside
                    // another group, after an operator) is the author's.
                    let at_start = t[h].line_start.is_some() || breaks.contains_key(&t[h].span.lo) || moved.iter().any(|&(a, _, _)| a == h);
                    if !at_start {
                        let p = (0..h).rev().find(|&k| !t[k].is_comment());
                        let fresh = p.map_or(false, |p| depth_at(t, p) == 0 && matches!(t[p].kind, Tk::FatArrow | Tk::Eq | Tk::Colon));
                        if !fresh {
                            continue;
                        }
                        note(&t[h], cont_s, &mut breaks);
                        head_col = cont_s;
                        moved.push((h, last_end, cont_s));
                        // A one-link chain that did not fit on its line moves
                        // and lists its arguments together, never moved alone
                        // (the user's ruling, 2026-10-12).
                        if one_link.is_none() && cont_s + span_width(src, t, h, last_end) <= CHAIN_WIDTH {
                            continue;
                        }
                    }
                }
                let arg_col = head_col + orig_col_of(src, t, callee).saturating_sub(orig_col_of(src, t, h)) + UNIT;
                // Every argument goes beneath, the first included (the
                // user's ruling, 2026-11-30: a template string is an argument).
                for &a in &args {
                    if t[a].line_start.is_none() {
                        note(&t[a], arg_col, &mut breaks);
                    }
                    moved.push((a, extent_end(t, a), arg_col));
                }
            }
        }
        // Inline lists of more than two items (the user's rule, 2026-09-29):
        // a literal, an inline declaration or an inline `match` of three
        // items or more goes one item per line, one unit past its head, the
        // commas dropped. Only a line with a single `\` at depth zero -- a
        // literal inside a literal is the author's -- and a list at the
        // line's start or right after `=`.
        {
            let bs: Vec<usize> = (0..t.len()).filter(|&k| t[k].kind == Tk::Backslash && depth_at(t, k) == 0).collect();
            if bs.len() == 1 && !in_stream(&streams, &t[bs[0]]) {
                let b = bs[0];
                let commas: Vec<usize> = ((b + 1)..t.len()).filter(|&k| t[k].kind == Tk::Comma && depth_at(t, k) == 0).collect();
                // Its fields on one line -- a field's chain continuing on the
                // lines below counts as on it (a run already broken).
                let one_line = ((b + 1)..t.len()).all(|k| t[k].line_start.is_none() || (t[k].kind == Tk::LArrow && depth_at(t, k) == 0));
                // A field whose value spans lines -- a chain of three links
                // or more -- makes the literal vertical too (the recursion
                // check, 2026-11-30: `Card\ id = 7, title = words <- iter$`
                // / `<- map ..` left the fields side by side).
                let field_spans = commas.len() >= 1
                    && !layout::pattern_backslash(t, 0, t.len(), b)
                    && chain_runs(&t[(b + 1)..]).iter().any(|r| r.len() >= 3 && depth_at(t, b + 1 + r[0]) == 0);
                // A literal too long for its line goes vertical too, fields
                // past its name (the recursion check, 2026-11-30: `(Card\ id
                // = 2, title = ..)` at 89 columns).
                // Not a pattern -- `Message.Move\ x, y =>`, `let P\ a, b =`:
                // its layout is the author's.
                let pattern = layout::pattern_backslash(t, 0, t.len(), b);
                let too_long = !pattern && commas.len() >= 1 && joined_width(src, t, 0, t.len()) > CHAIN_WIDTH;
                if (commas.len() >= 2 || field_spans || too_long) && one_line && commas.iter().all(|&c| c + 1 < t.len()) {
                    let head = if let Some(m) = (0..b).rev().find(|&k| t[k].is_kw("match") && depth_at(t, k) == 0) {
                        m
                    } else if t[0].is_kw("struct") || t[0].is_kw("enum") || t[0].is_kw("union") || (t[0].is_kw("pub") && t.len() > 1) {
                        0
                    } else {
                        let mut k = b;
                        // `Self` is a keyword and a literal's head: `Self\ a = 1, ..`.
                        while k > 0 && matches!(t[k - 1].kind, Tk::Ident | Tk::Dot | Tk::PathSep) && (!is_kw_text(&t[k - 1].text) || t[k - 1].text == "Self") {
                            k -= 1;
                        }
                        k
                    };
                    let at_start = t[head].line_start.is_some();
                    // `return` and `break` stand where `=` stands (2026-11-29).
                    let after_kw = head > 0
                        && depth_at(t, head - 1) == 0
                        && (t[head - 1].is_kw("return")
                            || t[head - 1].is_kw("break")
                            || (t[head - 1].kind == Tk::Lifetime && head > 1 && t[head - 2].is_kw("break")));
                    // The value stays on the `return` line (2026-12-01): the
                    // head where it stands, its fields one unit past it.
                    let after_eq = head > 0 && t[head - 1].kind == Tk::Eq && depth_at(t, head - 1) == 0;
                    if head < b && (at_start || after_eq || after_kw) {
                        let head_col = if at_start || after_kw { (orig_col_of(src, t, head) as isize + sh).max(0) as usize } else { cont_s };
                        if after_eq {
                            note(&t[head], cont_s, &mut breaks);
                        }
                        let item_col = head_col + UNIT;
                        // A declaration takes no mark with its body beneath:
                        // `enum Level` and the variants under it. A literal
                        // and a `match` keep their `\`.
                        let declaration = ["struct", "enum", "union", "pub"].iter().any(|k| t[0].is_kw(k));
                        if head == 0 && declaration {
                            drops.insert(t[b].span.lo);
                        }
                        note(&t[b + 1], item_col, &mut breaks);
                        for &c in &commas {
                            drops.insert(t[c].span.lo);
                            note(&t[c + 1], item_col, &mut breaks);
                        }
                        // The fields' chains are laid out on the next pass,
                        // each field a line of its own: broken now, for the
                        // line as it was, their links would fall to the
                        // fields' column and read as statements.
                        if field_spans {
                            for k in (b + 1)..t.len() {
                                if t[k].kind == Tk::LArrow && t[k].line_start.is_none() {
                                    breaks.remove(&t[k].span.lo);
                                }
                            }
                        }
                    }
                }
            }
        }
        // An arm's value too long for its line goes to a fresh line one step
        // in, never aligned deep right (the user's rule, 2026-09-29); a call
        // there then splits as any call does (the recursion check, c05).
        if let Some(fa) = (0..t.len()).find(|&k| t[k].kind == Tk::FatArrow && depth_at(t, k) == 0) {
            let last = t.iter().rposition(|x| !x.is_comment()).unwrap_or(0);
            let value = fa + 1;
            let single = value <= last && (value..=last).all(|k| t[k].line_start.is_none() || k == value);
            let opens = matches!(t[last].kind, Tk::Colon | Tk::Backslash);
            if single && !opens && t[value].line_start.is_none() && !t[value].is_kw("if") && joined_width(src, t, 0, last + 1) > CHAIN_WIDTH {
                let arm_col = (orig_col_of(src, t, 0) as isize + sh).max(0) as usize;
                note(&t[value], arm_col + UNIT, &mut breaks);
            }
        }
        // A literal in its isolation parens, `(Card\ id = 2, title = ..)`,
        // on a line too long for it: its fields go beneath, one unit past
        // its name, the commas dropped (the recursion check, 2026-11-30).
        for o in 0..t.len() {
            if t[o].kind != Tk::Open('(') || in_stream(&streams, &t[o]) {
                continue;
            }
            let Some(c) = matching_close_from(t, o) else { continue };
            let mut b = o + 1;
            while b < c && matches!(t[b].kind, Tk::Ident | Tk::Dot | Tk::PathSep) {
                b += 1;
            }
            if b == o + 1 || b >= c || t[b].kind != Tk::Backslash || (o..=c).any(|k| k > o && t[k].line_start.is_some()) {
                continue;
            }
            let d0 = depth_at(t, b);
            let commas: Vec<usize> = ((b + 1)..c).filter(|&k| t[k].kind == Tk::Comma && depth_at(t, k) == d0).collect();
            if commas.is_empty() || ((b + 1)..c).any(|k| t[k].kind == Tk::Backslash) {
                continue;
            }
            // The literal measured where it will stand: at its column when it
            // starts its line, else two units in (an argument beneath its
            // callee, beneath its `=`), to the end of its line.
            let col = if t[o].line_start.is_some() { (orig_col_of(src, t, o) as isize + sh).max(0) as usize } else { l.indent + 2 * UNIT };
            let own = joined_width(src, t, o, c + 1) - t[o].line_start.unwrap_or(0);
            if col + own <= CHAIN_WIDTH {
                continue;
            }
            let head_col = (orig_col_of(src, t, o + 1) as isize + sh).max(0) as usize;
            note(&t[b + 1], head_col + UNIT, &mut breaks);
            for &k in &commas {
                drops.insert(t[k].span.lo);
                note(&t[k + 1], head_col + UNIT, &mut breaks);
            }
        }
        // An `if` of more than two clauses (the user's rule, 2026-09-29):
        // `if c1: a else: if c2: b else: c` on one line goes on several,
        // each `else` under its `if` and each nested `if` one unit in. Only
        // an `if` that starts its line; the value of a `let` is the author's
        // (it takes `do:`, which changes the Rust).
        if t[0].is_kw("if") && layout::opens(t).is_none() {
            let elses: Vec<usize> = (0..t.len()).filter(|&k| t[k].is_kw("else") && depth_at(t, k) == 0).collect();
            let chained = elses.len() >= 2
                && elses[..(elses.len() - 1)].iter().all(|&e| e + 2 < t.len() && t[e + 1].kind == Tk::Colon && t[e + 2].is_kw("if"))
                && elses.iter().all(|&e| t[e].line_start.is_none());
            if chained {
                let mut col = (orig_col_of(src, t, 0) as isize + sh).max(0) as usize;
                for (n, &e) in elses.iter().enumerate() {
                    note(&t[e], col, &mut breaks);
                    if n + 1 < elses.len() {
                        note(&t[e + 2], col + UNIT, &mut breaks);
                        col += UNIT;
                    }
                }
            }
        }
        // Break after `=` -- a binding's, never a field's: after a literal's
        // `\`, every `=` belongs to a field (`Self\ a = 1, b = 2`).
        let field_eq = |eq: usize| (0..eq).any(|k| t[k].kind == Tk::Backslash && depth_at(t, k) == 0);
        if let Some(eq) = top_level_eq(t).filter(|&eq| !field_eq(eq)) {
            if let Some(first) = ((eq + 1)..t.len()).find(|&i| !t[i].is_comment()) {
                if t[first].line_start.is_none() {
                    let line_end = (first..t.len()).find(|&i| t[i].line_start.is_some()).unwrap_or(t.len());
                    // A paren block opened on this line -- `let _ = s <- spawn
                    // (move ||:` -- stays with its `=` unless the line is too
                    // long (the user's ruling, 2026-11-29, R2): its body goes
                    // one unit past its own header wherever that stands.
                    let block_group = layout::opens(t).is_some().then(|| innermost_open(t, t.len())).flatten().filter(|&g| t[g].kind == Tk::Open('('));
                    // A chain of two links or more on the line is the chain
                    // rules' (`=` ends its line), as before.
                    let arrows = (first..line_end).filter(|&i| t[i].kind == Tk::LArrow && depth_at(t, i) == 0).count();
                    let header_long = joined_width(src, t, 0, line_end) > CHAIN_WIDTH || arrows >= 2;
                    let open_past_line = (first..line_end).any(|i| {
                        matches!(t[i].kind, Tk::Open('(') | Tk::Open('['))
                            && matching_close_from(t, i).map_or(true, |c| c >= line_end)
                            && (Some(i) != block_group || header_long)
                    });
                    // A chain that begins on the `=` line and goes on for
                    // two or more links: `=` ends its line. A receiver with
                    // one continuation link stays with its `=`.
                    let on_line = (first..line_end).any(|i| t[i].kind == Tk::LArrow && depth_at(t, i) == 0);
                    let links = (first..t.len())
                        .filter(|&i| t[i].kind == Tk::LArrow && depth_at(t, i) == 0 && (t[i].line_start.is_some() || breaks.contains_key(&t[i].span.lo)) && !joins.contains(&t[i].span.lo))
                        .count();
                    let vertical_chain = on_line && links >= 2;
                    // A value whose arguments were just listed beneath their
                    // callee is vertical too: `=` ends its line.
                    let vertical_args = (first..line_end).any(|i| breaks.contains_key(&t[i].span.lo));
                    // A block literal (the user's rule, 2026-09-10): `let u =
                    // User\` with the fields beneath puts `User\` on its own
                    // line, so the fields sit one unit past the literal's own
                    // column and it is plain what belongs to what.
                    // A match is a specification block in use, like a
                    // literal: `let r =` ends its line, `match n\` starts the
                    // next, and the arms sit one unit past it (the user's
                    // rule, 2026-09-18).
                    let block_literal = layout::opens(t).is_some()
                        && (first..line_end).rev().find(|&i| !t[i].is_comment()).map_or(false, |i| t[i].kind == Tk::Backslash);
                    if open_past_line || vertical_chain || vertical_args || block_literal {
                        note(&t[first], cont_s, &mut breaks);
                    }
                }
            }
        }
        noted.sort_unstable();
        let line_hi = t.last().map_or(0, |x| x.span.hi);
        for (n, &(lo, d)) in noted.iter().enumerate() {
            // Within the logical line: to the next break.
            let to = noted.get(n + 1).map(|&(next, _)| next).unwrap_or(line_hi);
            shifts.push((lo, to, d));
        }
        // The block beneath a moved header only needs to stay deeper than
        // the line holding its keyword: shifted by what that takes, and no
        // more. When the keyword is on the moved part (`if c:` after `let x
        // =`), that is the header's last line; when it begins the header and
        // a chain follows (`match v` / `<- iter$` / `<- max$\`), it is the
        // first -- the arms belong under `match`, not under the chain's last
        // link (a layout bug found 2026-09-29; fixed 2026-10-04).
        // When the moved part holds the block's opener -- `(if c:` moved
        // under its callee -- the block moves with it, by the same amount:
        // the body indented from its header and `else` under its `if`,
        // whatever the nesting (the user's rules, 2026-11-29).
        let opener_shift = if last_hi > line_hi {
            opener_token(t).and_then(|o| {
                let lo = t[o].span.lo;
                // The break that moved the opener: by how far its first token
                // moved, column for column.
                let &(n_lo, nd) = noted.iter().filter(|&&(n_lo, _)| n_lo <= lo).last()?;
                let idx = t.iter().position(|x| x.span.lo == n_lo)?;
                let new = *breaks.get(&n_lo)? as isize;
                // The opener's new column: on the moved part's own line, it
                // moved with the break; on a later line of that part, by the
                // part's shift.
                let same_line = ((idx + 1)..=o).all(|k| t[k].line_start.is_none());
                let open_orig = orig_col_of(src, t, o) as isize;
                let open_new = if same_line { new + open_orig - orig_col_of(src, t, idx) as isize } else { open_orig + nd };
                let body_ind = lines.get(li + 1).map(|n| n.indent)? as isize;
                // A body written relative to its opener keeps its shape (the
                // `else` under its `if`); one written relative to the line
                // (`push (Card\` / fields one unit in) goes one unit past the
                // opener.
                Some(if body_ind > open_orig { open_new - open_orig } else { open_new + UNIT as isize - body_ind })
            })
        } else {
            None
        };
        if let Some(d) = opener_shift.filter(|&d| d != 0) {
            shifts.push((line_hi, last_hi, d));
        } else if let Some(&(_, _)) = noted.last() {
            if last_hi > line_hi {
                let kw = t.iter().rposition(|x| {
                    matches!(x.text.as_str(), "match" | "if" | "else" | "while" | "for" | "loop" | "do")
                        && x.kind == Tk::Ident
                        && depth_at(t, t.iter().position(|y| std::ptr::eq(y, x)).unwrap_or(0)) == 0
                });
                let kw_ind = match kw {
                    Some(k) => noted
                        .iter()
                        .filter(|&&(lo, _)| lo <= t[k].span.lo)
                        .last()
                        .map(|&(lo, _)| breaks.get(&lo).copied().unwrap_or(0))
                        .unwrap_or_else(|| orig_col_of(src, t, 0)),
                    None => noted.last().map(|&(lo, _)| breaks.get(&lo).copied().unwrap_or(0)).unwrap_or(0),
                };
                let body_ind = lines.get(li + 1).map(|n| n.indent).unwrap_or(0);
                if body_ind <= kw_ind {
                    shifts.push((line_hi, last_hi, (kw_ind + UNIT) as isize - body_ind as isize));
                }
            }
        }
    }
    if breaks.is_empty() && joins.is_empty() && drops.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + 64);
    let mut prev_hi = 0usize;
    for t in &all {
        let lo = t.span.lo as usize;
        if drops.contains(&t.span.lo) {
            prev_hi = t.span.hi as usize;
            continue;
        }
        match breaks.get(&t.span.lo) {
            Some(&ind) => {
                // Drop the horizontal gap, keep a trailing comment's place.
                let gap = &src[prev_hi..lo];
                let trimmed = gap.trim_end_matches(' ');
                out.push_str(trimmed);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                for _ in 0..ind {
                    out.push(' ');
                }
            }
            None if joins.contains(&t.span.lo) => out.push(' '),
            None => {
                let gap = &src[prev_hi..lo];
                // A later physical line of a logical line that was moved:
                // its indentation shifts by the same amount.
                let shift: isize = shifts.iter().filter(|&&(from, to, _)| t.span.lo > from && t.span.lo <= to).map(|&(_, _, d)| d).sum();
                if shift != 0 && gap.contains('\n') && t.line_start.is_some() {
                    let nl = gap.rfind('\n').unwrap();
                    out.push_str(&gap[..=nl]);
                    let ind = (t.line_start.unwrap_or(0) as isize + shift).max(0) as usize;
                    for _ in 0..ind {
                        out.push(' ');
                    }
                } else {
                    out.push_str(gap);
                }
            }
        }
        out.push_str(&src[lo..(t.span.hi as usize)]);
        prev_hi = t.span.hi as usize;
    }
    out.push_str(&src[prev_hi..]);
    out
}

/// Isolation parens belong to the argument they isolate, not to the callee
/// (the user's ruling, 2026-11-30): a `(` never ends a line after its
/// callee -- `<- map (` / `|n|:` is the JS style. With a short callee the
/// argument starts on the callee's line, `<- map (|n|:`; when that line
/// would pass `CHAIN_WIDTH`, the `(` goes down with its argument: `<- map`
/// / `(|n|:`. Not for a tuple (its parens are its brackets), a path group
/// (`use a.(`), a group in a brace body (Rust's, a DSL's) or in a `~`
/// stream, or a `(` followed by a comment.
fn attach_openers(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let starts = line_starts(src);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut brace = 0i32;
    for i in 0..toks.len() {
        match toks[i].kind {
            Tk::Open('{') => brace += 1,
            Tk::Close('}') => brace -= 1,
            _ => {}
        }
        let t = &toks[i];
        if !matches!(t.kind, Tk::Open('(') | Tk::Open('[')) || brace > 0 || i + 1 >= toks.len() {
            continue;
        }
        let next = &toks[i + 1];
        // A tuple's or an array's opener goes with its first item (the
        // user's ruling, 2026-11-30): `let t =` / `( "longvalues",`.
        {
            let close = matching_close_from(&toks, i);
            let collection = match (t.kind.clone(), close) {
                (Tk::Open('('), Some(c)) => is_tuple(&toks, i, c) && !(i > 0 && toks[i - 1].kind == Tk::Dot),
                (Tk::Open('['), Some(_)) => is_array(&toks, i) && !(i > 0 && toks[i - 1].kind == Tk::Punct && toks[i - 1].text == "!"),
                _ => false,
            };
            let ls = (0..i).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
            let tilde = (ls..i).any(|k| toks[k].kind == Tk::Punct && toks[k].text == "~");
            if collection {
                if tilde {
                    continue;
                }
                if next.line_start.is_some() && !next.is_comment() {
                    edits.push((t.span.hi as usize, next.span.lo as usize, String::new()));
                }
                // A collection over several lines has one item per line (the
                // user's rulings, 2026-10-16 and 2026-11-30): every item
                // after a comma starts its own line -- `), (Rectangle\` ->
                // `),` / `(Rectangle\`, `( a b, f` / `(x)` -> `( a b,` / `f`.
                if let Some(c) = close {
                    let spans = toks[c].line != t.line;
                    let mut d = 0i32;
                    for k in (i + 1)..c {
                        match toks[k].kind {
                            Tk::Open(_) => d += 1,
                            Tk::Close(_) => d -= 1,
                            Tk::Comma if d == 0 && spans => {
                                let n = &toks[k + 1];
                                if k + 1 < c && n.line_start.is_none() && !n.is_comment() {
                                    edits.push((toks[k].span.hi as usize, n.span.lo as usize, "\n".to_string()));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }
        }
        if t.kind != Tk::Open('(') || i == 0 {
            continue;
        }
        let prev = &toks[i - 1];
        // Last on its line, its argument on the next, after a callee.
        if next.line_start.is_none() || next.is_comment() || prev.line != t.line {
            continue;
        }
        let callee = match prev.kind {
            Tk::Ident => !is_kw_text(&prev.text) || prev.text == "Self",
            Tk::Close(')') | Tk::Close(']') | Tk::Str | Tk::Int | Tk::Float | Tk::Char => true,
            Tk::Punct => prev.text == "!",
            _ => false,
        };
        if !callee {
            continue;
        }
        // A `~` call's stream on this line: its layout is the DSL's.
        let line_first = (0..i).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
        if (line_first..i).any(|k| toks[k].kind == Tk::Punct && toks[k].text == "~") {
            continue;
        }
        // A tuple: a comma at the group's own depth.
        let Some(close) = matching_close_from(&toks, i) else { continue };
        let mut d = 0i32;
        let tuple = ((i + 1)..close).any(|k| {
            match toks[k].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                _ => {}
            }
            d == 0 && toks[k].kind == Tk::Comma
        });
        if tuple {
            continue;
        }
        // The argument's first line, measured where it would stand.
        let line_end = ((i + 2)..toks.len()).find(|&k| toks[k].line_start.is_some()).unwrap_or(toks.len());
        let first_line = src[(next.span.lo as usize)..(toks[line_end - 1].span.hi as usize)].trim_end();
        let col = orig_col(t, &starts);
        // Its later lines -- a block's body, a literal's fields -- one unit
        // past the argument's header, as the plan will put them.
        let body: Vec<&str> = (line_end..=close)
            .filter(|&k| toks[k].line_start.is_some())
            .filter_map(|k| src[starts[toks[k].line - 1]..].lines().next())
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"))
            .collect();
        let base = body.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
        let widest = body.iter().map(|l| l.trim_end().len().saturating_sub(base)).max().unwrap_or(0);
        let fits = col + 1 + first_line.len() <= CHAIN_WIDTH && (body.is_empty() || col + 1 + UNIT + widest <= CHAIN_WIDTH);
        if fits {
            // `<- map (` + `|n|:` -> `<- map (|n|:`
            edits.push((t.span.hi as usize, next.span.lo as usize, String::new()));
        } else {
            // `<- very_long_callee (` + `|n|:` -> `<- very_long_callee` / `(|n|:`
            let gap = &src[(t.span.hi as usize)..(next.span.lo as usize)];
            edits.push((prev.span.hi as usize, t.span.hi as usize, String::new()));
            edits.push((t.span.hi as usize, next.span.lo as usize, format!("{gap}(")));
        }
    }
    // A closure whose body is a literal: the literal stays on the closure's
    // line, written tight (the user's ruling, 2026-11-29, F2): `(|c|` /
    // `Dtc\` -> `(|c| Dtc\`, its fields beneath.
    for i in 1..toks.len().saturating_sub(1) {
        let t = &toks[i];
        if !(t.kind == Tk::Punct && t.text == "|") || toks[i + 1].line_start.is_none() {
            continue;
        }
        // The closing `|` of a closure's parameters, opened after `(`.
        let Some(o) = (0..i).rev().find(|&k| toks[k].kind == Tk::Punct && toks[k].text == "|") else { continue };
        if o == 0 || !(toks[o - 1].kind == Tk::Open('(') || toks[o - 1].is_kw("move")) || toks[(o + 1)..i].iter().any(|x| x.line != t.line) {
            continue;
        }
        // The next line: `Path\` and nothing after the `\` on it.
        let n = i + 1;
        let mut h = n;
        while h < toks.len() && matches!(toks[h].kind, Tk::Ident | Tk::Dot | Tk::PathSep) && toks[h].line == toks[n].line {
            h += 1;
        }
        let literal = h > n && h < toks.len() && toks[h].kind == Tk::Backslash && toks.get(h + 1).map_or(true, |x| x.line_start.is_some());
        if literal && toks[n].kind == Tk::Ident {
            edits.push((t.span.hi as usize, toks[n].span.lo as usize, " ".to_string()));
        }
    }
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort();
    edits.dedup();
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for (a, b, rep) in edits {
        if a < at {
            continue;
        }
        out.push_str(&src[at..a]);
        out.push_str(&rep);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// Is the group opened at `o` (closed at `c`) a tuple -- a comma at its own
/// depth? Commas inside a closure's parameters (`(|a, b| ..)`) or a generic
/// list (`(m: HashMap<String, u32>)`) do not count.
fn is_tuple(toks: &[Token], o: usize, c: usize) -> bool {
    let mut d = 0i32;
    let mut angle = 0i32;
    let mut k = o + 1;
    while k < c {
        let t = &toks[k];
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            // A generic list is tight on its name, `HashMap<` or `.<`.
            Tk::Lt if k > 0 && toks[k - 1].span.hi == t.span.lo && matches!(toks[k - 1].kind, Tk::Ident | Tk::Dot) => angle += 1,
            Tk::Gt if angle > 0 => angle -= 1,
            Tk::Punct if d == 0 && angle == 0 && t.text == "|" => {
                // A closure's parameters: skip to the closing `|`.
                let opens = k == o + 1 || toks[k - 1].is_kw("move") || matches!(toks[k - 1].kind, Tk::Comma | Tk::Open(_) | Tk::Eq);
                if opens {
                    k += 1;
                    while k < c && !(toks[k].kind == Tk::Punct && toks[k].text == "|") {
                        k += 1;
                    }
                }
            }
            Tk::Comma if d == 0 && angle == 0 => return true,
            // A literal's fields: its commas are the literal's
            // (`push (Card\ id = 1, title = t)` isolates one value).
            Tk::Backslash if d == 0 => return false,
            _ => {}
        }
        k += 1;
    }
    false
}

/// Does the array at `o` list items -- a comma at its own depth? A slice or
/// array type (`[i32]`, `[u8; 4]`) and a repeat (`[0; 4]`) do not.
fn lists_items(toks: &[Token], o: usize) -> bool {
    matching_close_from(toks, o).map_or(false, |c| is_tuple_like(toks, o, c))
}

fn is_tuple_like(toks: &[Token], o: usize, c: usize) -> bool {
    is_tuple(toks, o, c)
}

/// Is the `[` at `o` an array -- not an index (`v[0]`, `v [0]`: a bracket
/// after an operand always indexes), an attribute (`#[`) or a macro's own
/// bracket (`vec! [`)?
fn is_array(toks: &[Token], o: usize) -> bool {
    if toks[o].kind != Tk::Open('[') {
        return false;
    }
    let Some(p) = (0..o).rev().find(|&k| !toks[k].is_comment()) else { return true };
    let prev = &toks[p];
    let operand = match prev.kind {
        Tk::Ident => !is_kw_text(&prev.text) || prev.text == "Self" || prev.text == "self",
        Tk::Close(_) | Tk::Str | Tk::Int | Tk::Float | Tk::Char | Tk::TupleIdx | Tk::Hash => true,
        Tk::Punct => matches!(prev.text.as_str(), "!" | "$" | "?"),
        _ => false,
    };
    !operand
}

/// Spaces inside a tuple's and an array's brackets (the user's ruling,
/// 2026-11-30): `( "a", 12 )`, `[ 1, 2, 3 ]`, a `use` group `.( Entry,
/// HashMap )`. Isolation parens stay tight. Not in a `~` stream, a brace
/// body or an attribute; `()` and `[]` stay as they are.
fn bracket_spaces(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let streams: Vec<(u32, u32)> = layout::lines(toks.clone()).iter().flat_map(|l| tilde_streams(&l.toks)).collect();
    let mut edits: Vec<(usize, usize, &str)> = Vec::new();
    let mut brace = 0i32;
    let mut attr: Vec<usize> = Vec::new(); // closers of open attributes
    for i in 0..toks.len() {
        let t = &toks[i];
        match t.kind {
            Tk::Open('{') => brace += 1,
            Tk::Close('}') => brace -= 1,
            _ => {}
        }
        if t.kind == Tk::Open('[') && i > 0 && toks[i - 1].kind == Tk::Hash {
            if let Some(c) = matching_close_from(&toks, i) {
                attr.push(c);
            }
        }
        attr.retain(|&c| c > i);
        if brace > 0 || !attr.is_empty() || in_stream(&streams, t) {
            continue;
        }
        let Some(c) = matches!(t.kind, Tk::Open('(') | Tk::Open('[')).then(|| matching_close_from(&toks, i)).flatten() else { continue };
        if c == i + 1 {
            continue;
        }
        let target = match t.kind {
            Tk::Open('(') => is_tuple(&toks, i, c) && !(i > 0 && toks[i - 1].kind == Tk::Punct && toks[i - 1].text == "!"),
            _ => is_array(&toks, i) && lists_items(&toks, i),
        };
        // A `~` call on the opener's line: the stream is the DSL's.
        let ls = (0..i).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
        if !target || (ls..i).any(|k| toks[k].text == "~" || toks[k].text.ends_with('~')) {
            continue;
        }
        // The items' commas: one space after each, `[ 1, 2, 3 ]`.
        let mut d = 0i32;
        for k in (i + 1)..c {
            match toks[k].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Comma if d == 0 => {
                    // No gap before an item's comma: `height = 12)    ,` -> `),`.
                    let pv = &toks[k - 1];
                    if pv.span.hi < toks[k].span.lo && toks[k].line_start.is_none() && !pv.is_comment() {
                        edits.push((pv.span.hi as usize, toks[k].span.lo as usize, ""));
                    }
                    if k + 1 < c && toks[k + 1].line_start.is_none() && toks[k].span.hi == toks[k + 1].span.lo {
                        edits.push((toks[k].span.hi as usize, toks[k + 1].span.lo as usize, " "));
                    }
                }
                _ => {}
            }
        }
        let next = &toks[i + 1];
        if next.line_start.is_none() && !next.is_comment() {
            edits.push((t.span.hi as usize, next.span.lo as usize, " "));
        }
        let last = &toks[c - 1];
        if toks[c].line_start.is_none() && !last.is_comment() {
            edits.push((last.span.hi as usize, toks[c].span.lo as usize, " "));
        }
    }
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_unstable();
    edits.dedup();
    let mut out = String::with_capacity(src.len() + edits.len());
    let mut at = 0;
    for (a, b, rep) in edits {
        if a < at {
            continue;
        }
        out.push_str(&src[at..a]);
        out.push_str(rep);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// A `use` group is a path (the user's ruling, 2026-11-30): it stays on one
/// line, `use std.collections.hash_map.( Entry, HashMap )`, until it cannot
/// fit; then it folds, the `.(` on the next line under the path's first dot,
/// one item per line after `.( `, the `)` ending the last. A group nested in
/// the group is left as written.
fn use_groups(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let lines = layout::lines(toks);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for l in &lines {
        let t: Vec<&Token> = l.toks.iter().filter(|x| !x.is_comment()).collect();
        if t.len() != l.toks.len() {
            continue; // comments inside: the author's
        }
        let u = t.iter().position(|x| x.is_kw("use"));
        let Some(u) = u.filter(|&u| t[..u].iter().all(|x| x.is_kw("pub") || matches!(x.kind, Tk::Open('(') | Tk::Close(')')) || x.is_kw("crate") || x.is_kw("super"))) else { continue };
        // The group: `.(` after the path, closing at the line's end.
        let Some(g) = ((u + 1)..t.len()).find(|&k| t[k].kind == Tk::Open('(')) else { continue };
        if g == 0 || t[g - 1].kind != Tk::Dot || t.last().map_or(true, |x| x.kind != Tk::Close(')')) {
            continue;
        }
        if t[(g + 1)..(t.len() - 1)].iter().any(|x| matches!(x.kind, Tk::Open(_))) {
            continue; // a nested group
        }
        // Items, each as its tokens' text joined by single spaces where the
        // source had a gap.
        let mut items: Vec<String> = vec![String::new()];
        let mut trailing = false;
        for k in (g + 1)..(t.len() - 1) {
            if t[k].kind == Tk::Comma {
                items.push(String::new());
                trailing = k == t.len() - 2;
                continue;
            }
            let cur = items.last_mut().unwrap();
            if !cur.is_empty() && t[k - 1].span.hi != t[k].span.lo && t[k - 1].kind != Tk::Comma {
                cur.push(' ');
            }
            cur.push_str(&t[k].text);
        }
        if trailing {
            items.pop();
        }
        if items.iter().any(|x| x.is_empty()) {
            continue;
        }
        let head = src[(t[0].span.lo as usize)..(t[g - 1].span.lo as usize)].split_whitespace().collect::<Vec<_>>().join(" ");
        let comma_end = if trailing { "," } else { "" };
        let one = format!("{head}.( {}{comma_end} )", items.join(", "));
        let indent = l.indent;
        let text = if indent + one.len() <= CHAIN_WIDTH {
            one
        } else {
            // Under the first dot of the path.
            let dot_col = indent + head.find('.').unwrap_or(head.len());
            let pad = " ".repeat(dot_col);
            let mut s = format!("{head}\n{pad}.( ");
            for (n, it) in items.iter().enumerate() {
                if n > 0 {
                    s.push_str(&format!(",\n{pad}   "));
                }
                s.push_str(it);
            }
            s.push_str(&format!("{comma_end} )"));
            s
        };
        let a = t[0].span.lo as usize;
        let b = t.last().unwrap().span.hi as usize;
        if src[a..b] != text {
            edits.push((a, b, text));
        }
    }
    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for (a, b, rep) in edits {
        out.push_str(&src[at..a]);
        out.push_str(&rep);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// A tuple or an array on one line that the line cannot hold goes one item
/// per line, the items under the first, the closer ending the last (the
/// user's rulings, 2026-11-30; the recursion check found a 121-column tuple
/// left whole). The outermost one on the line; never in a `~` stream, a
/// brace body or an attribute.
fn split_long_collections(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut brace = 0i32;
    let mut done_line = 0usize;
    for i in 0..toks.len() {
        match toks[i].kind {
            Tk::Open('{') => brace += 1,
            Tk::Close('}') => brace -= 1,
            _ => {}
        }
        let t = &toks[i];
        if brace > 0 || t.line <= done_line || !matches!(t.kind, Tk::Open('(') | Tk::Open('[')) {
            continue;
        }
        // The line's code, without a trailing comment.
        let width = {
            let mut last = i;
            while last + 1 < toks.len() && toks[last + 1].line == t.line && !toks[last + 1].is_comment() {
                last += 1;
            }
            let line_lo = src[..(t.span.lo as usize)].rfind('\n').map_or(0, |n| n + 1);
            toks[last].span.hi as usize - line_lo
        };
        if width <= CHAIN_WIDTH {
            continue;
        }
        // A value: not a type (after `:`, `->`, `<`, `&` in a signature), not
        // a pattern (before a `let`'s `=`, before `=>`, between `for` and
        // `in`, a closure's parameters).
        let ls0 = (0..i).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
        let prev = if i > 0 { Some(&toks[i - 1]) } else { None };
        let type_pos = prev.map_or(false, |p| matches!(p.kind, Tk::Colon | Tk::Lt) || p.text == "->");
        let line_end = (i..toks.len()).find(|&k| toks[k].line != t.line).unwrap_or(toks.len());
        let eq_after = (i..line_end).any(|k| toks[k].kind == Tk::Eq && depth_at(&toks[ls0..line_end], k - ls0) == 0);
        let let_pattern = toks[ls0].is_kw("let") && eq_after;
        let arm_pattern = (i..line_end).any(|k| toks[k].kind == Tk::FatArrow);
        let for_pattern = (ls0..i).any(|k| toks[k].is_kw("for")) && (i..line_end).any(|k| toks[k].is_kw("in"));
        let in_params = (ls0..i).filter(|&k| toks[k].kind == Tk::Punct && toks[k].text == "|").count() % 2 == 1;
        let in_sig = toks[ls0].is_kw("fn") || (toks[ls0].is_kw("pub") && (ls0..i).any(|k| toks[k].is_kw("fn")));
        if type_pos || let_pattern || arm_pattern || for_pattern || in_params || in_sig {
            continue;
        }
        let Some(c) = matching_close_from(&toks, i) else { continue };
        if toks[c].line != t.line {
            continue;
        }
        let collection = match t.kind {
            Tk::Open('(') => is_tuple(&toks, i, c) && !(i > 0 && matches!(toks[i - 1].kind, Tk::Dot) || i > 0 && toks[i - 1].text == "!"),
            _ => is_array(&toks, i) && lists_items(&toks, i) && !(i > 0 && toks[i - 1].text == "!"),
        };
        let ls = (0..i).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
        let stream = (ls..i).any(|k| toks[k].text == "~" || toks[k].text.ends_with('~') || toks[k].kind == Tk::Hash);
        if !collection || stream {
            continue;
        }
        // Break after each of its own commas; the plan puts the items
        // under the first.
        let mut d = 0i32;
        for k in (i + 1)..c {
            match toks[k].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Comma if d == 0 && k + 1 < c => {
                    let pad = " ".repeat(toks[i + 1].span.lo as usize - src[..(toks[i + 1].span.lo as usize)].rfind('\n').map_or(0, |n| n + 1));
                    edits.push((toks[k].span.hi as usize, toks[k + 1].span.lo as usize, format!("\n{pad}")));
                }
                _ => {}
            }
        }
        done_line = t.line;
    }
    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + edits.len() * 8);
    let mut at = 0;
    for (a, b, rep) in edits {
        out.push_str(&src[at..a]);
        out.push_str(&rep);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// The user's rule 4 (2026-11-29): a short body may sit on its `if`'s and
/// `else`'s line -- `if c: a else: b` on one line while it fits; when that
/// line is too long, on two, the `else` under its `if`:
///
/// ```text
/// if n > 100: String.from "a really big number"
/// else: String.from "a modest number"
/// ```
///
/// An `if` value (after `=`, `=>`, `return`, `break`) first goes on a line of
/// its own, one unit in, as a block `if` value does. Only a line that holds
/// the whole `if` at its own depth; never in a `~` stream.
fn inline_if_split(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let lines: Vec<&str> = src.split('\n').collect();
    let mut by_line: Vec<Vec<&Token>> = vec![Vec::new(); lines.len() + 1];
    for t in &toks {
        if t.line >= 1 && t.line <= lines.len() {
            by_line[t.line - 1].push(t);
        }
    }
    let mut line_lo = Vec::with_capacity(lines.len());
    let mut at = 0usize;
    for l in &lines {
        line_lo.push(at);
        at += l.len() + 1;
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let lt = &by_line[i];
        let width = line.trim_end().len();
        let ind = line.len() - line.trim_start().len();
        // The next line deeper continues this one: not a whole `if` here.
        let next_deeper = lines[(i + 1)..].iter().find(|l| !l.trim().is_empty()).map_or(false, |l| l.len() - l.trim_start().len() > ind);
        if width <= CHAIN_WIDTH || lt.is_empty() || next_deeper || lt.iter().any(|t| t.text == "~" || t.text.ends_with('~')) {
            out.push(line.to_string());
            continue;
        }
        // Depth of each token within the line.
        let mut d = 0i32;
        let mut depth = Vec::with_capacity(lt.len());
        for t in lt.iter() {
            if matches!(t.kind, Tk::Close(_)) {
                d -= 1;
            }
            depth.push(d);
            if matches!(t.kind, Tk::Open(_)) {
                d += 1;
            }
        }
        if d != 0 {
            out.push(line.to_string());
            continue;
        }
        let col = |k: usize| lt[k].span.lo as usize - line_lo[i];
        // A closure's body written on its header's line, `(|n|: if c: a
        // else: b)`: the `if` goes on the next line one unit past `|n|`, its
        // `else` under it -- the rule holds whatever the nesting (the
        // recursion check, 2026-11-30).
        let in_closure = (1..lt.len()).find(|&k| {
            lt[k].is_kw("if") && depth[k] > 0 && lt[k - 1].kind == Tk::Colon && k >= 2 && lt[k - 2].kind == Tk::Punct && lt[k - 2].text == "|"
        });
        if let Some(f) = in_closure {
            let dd = depth[f];
            // The group's end: where the depth drops below the `if`'s.
            let end = ((f + 1)..lt.len()).find(|&k| depth[k] < dd).unwrap_or(lt.len());
            let elses: Vec<usize> = ((f + 1)..end).filter(|&k| depth[k] == dd && lt[k].is_kw("else") && lt.get(k + 1).map_or(false, |x| x.kind == Tk::Colon || x.is_kw("if"))).collect();
            // The closure's parameters open at the `|` before them.
            let open = (0..(f - 2)).rev().find(|&k| lt[k].kind == Tk::Punct && lt[k].text == "|");
            // Nothing after the group's `)` on this line but the line's end.
            let tail_free = (end..lt.len()).all(|k| matches!(lt[k].kind, Tk::Close(_)));
            if let (Some(o), false, true) = (open, elses.is_empty(), tail_free) {
                let body_col = col(o) + UNIT;
                out.push(line[..col(f)].trim_end().to_string());
                let mut cuts: Vec<usize> = vec![col(f)];
                cuts.extend(elses.iter().map(|&k| col(k)));
                for (n, &c) in cuts.iter().enumerate() {
                    let e = cuts.get(n + 1).copied().unwrap_or(line.len());
                    out.push(format!("{}{}", " ".repeat(body_col), line[c..e].trim_end()));
                }
                continue;
            }
        }
        // The `else`s at depth zero, each followed by `:` and a body.
        let elses: Vec<usize> = (0..lt.len())
            .filter(|&k| depth[k] == 0 && lt[k].is_kw("else") && lt.get(k + 1).map_or(false, |x| x.kind == Tk::Colon || x.is_kw("if")))
            .collect();
        let Some(&first_else) = elses.first() else {
            out.push(line.to_string());
            continue;
        };
        let Some(f) = (0..first_else).find(|&k| depth[k] == 0 && lt[k].is_kw("if")) else {
            out.push(line.to_string());
            continue;
        };
        let value = f > 0 && matches!(lt[f - 1].kind, Tk::Eq | Tk::FatArrow);
        // After `return` or `break` the value stays on its line (the user's
        // ruling, 2026-12-01): the `if` where it stands, its `else` under it.
        let kw_value = f > 0 && (lt[f - 1].is_kw("return") || lt[f - 1].is_kw("break") || (lt[f - 1].kind == Tk::Lifetime && f > 1 && lt[f - 2].is_kw("break")));
        let prefix = if kw_value { line[..col(f)].to_string() } else { String::new() };
        if f > 0 && !value && !kw_value {
            out.push(line.to_string()); // an `if` mid-line in an operand: the author's
            continue;
        }
        let (head, if_col) = if value { (line[..col(f)].trim_end().to_string(), ind + UNIT) } else { (String::new(), col(f)) };
        if value {
            out.push(head);
        }
        let mut cuts: Vec<usize> = vec![col(f)];
        cuts.extend(elses.iter().map(|&k| col(k)));
        let parts: Vec<String> = cuts.iter().enumerate().map(|(n, &c)| {
            let end = cuts.get(n + 1).copied().unwrap_or(line.len());
            line[c..end].trim_end().to_string()
        }).collect();
        // Still too long on two lines: block form, each body beneath its
        // `if`/`else` (the recursion check, 2026-11-30, c07). Only a plain
        // `if c: a` / `else: b` -- an `else if` chain stays on its lines.
        let simple = elses.len() == 1 && lt.get(elses[0] + 1).map_or(false, |x| x.kind == Tk::Colon);
        if simple && parts.iter().any(|p| if_col + p.len() > CHAIN_WIDTH) {
            // The `:` that ends the `if`'s header: the first at depth zero.
            let if_colon = ((f + 1)..elses[0]).find(|&k| depth[k] == 0 && lt[k].kind == Tk::Colon);
            if let Some(ic) = if_colon {
                let rel = |k: usize| col(k) + lt[k].text.len() - col(f);
                let if_head = parts[0][..rel(ic)].trim_end();
                let if_body = parts[0][rel(ic)..].trim();
                let else_body = parts[1]["else:".len()..].trim();
                out.push(if kw_value { format!("{prefix}{if_head}") } else { format!("{}{}", " ".repeat(if_col), if_head) });
                out.push(format!("{}{}", " ".repeat(if_col + UNIT), if_body));
                out.push(format!("{}else:", " ".repeat(if_col)));
                out.push(format!("{}{}", " ".repeat(if_col + UNIT), else_body));
                continue;
            }
        }
        for (n, p) in parts.iter().enumerate() {
            if n == 0 && kw_value {
                out.push(format!("{prefix}{p}"));
            } else {
                out.push(format!("{}{}", " ".repeat(if_col), p));
            }
        }
    }
    out.join("\n")
}

/// Parens belong to the argument they isolate (the user's ruling,
/// 2026-11-30): a line holding only closing parens -- `)`, `))` -- joins the
/// line above, so the `)` ends the argument's last line. Not after a line comment (the `)` would be commented
/// out) and never inside a `~` call's stream, whose line breaks are the
/// DSL's. A tuple's, an array's and a `use` group's closer joins too
/// (2026-11-30): `( "a",` / `12 )`.
fn join_closers(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let mut cut: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let array_close = t.kind == Tk::Close(']') && matching_open(&toks, i).map_or(false, |o| is_array(&toks, o) && !(o > 0 && toks[o - 1].kind == Tk::Punct && toks[o - 1].text == "!"));
        if (t.kind == Tk::Close(')') || array_close) && t.line_start.is_some() && i > 0 {
            // The run of closers on this line, and nothing after it on the line.
            let mut j = i;
            while j + 1 < toks.len() && matches!(toks[j + 1].kind, Tk::Close(')') | Tk::Close(']') | Tk::Comma) && toks[j + 1].line_start.is_none() {
                j += 1;
            }
            // What may follow on the closer's line and still join: nothing,
            // or the group's application -- `)$`, `) 4` -- when the group is
            // called (`(||:` .. `)$`): the `)` ends the body's last line as
            // any isolating paren's does (2026-11-30). A chain or an
            // operator after it keeps its line.
            let applied = t.kind == Tk::Close(')') && j == i && {
                let rest: Vec<&Token> = toks[(j + 1)..].iter().take_while(|n| n.line_start.is_none()).collect();
                !rest.is_empty()
                    && !rest.iter().any(|n| n.is_comment())
                    && (rest.len() == 1 && rest[0].kind == Tk::Punct && rest[0].text == "$" && rest[0].span.lo == t.span.hi
                        || rest.iter().all(|n| matches!(n.kind, Tk::Ident | Tk::Int | Tk::Float | Tk::Str | Tk::Char) && !crate::rules::is_keyword(&n.text)))
            };
            let alone = applied || toks.get(j + 1).map_or(true, |n| n.line_start.is_some());
            let prev = &toks[i - 1];
            let in_tilde = matching_open(&toks, i).map_or(true, |o| {
                let ls = (0..o).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
                (ls..i).any(|k| toks[k].kind == Tk::Punct && toks[k].text == "~")
            });
            // A tuple's, an array's and a `use` group's closer ends their
            // last item too (the user's ruling, 2026-11-30): `"long" )`.
            if alone && !prev.is_comment() && !in_tilde {
                // `)    , ]` -> `), ]`: the run's own gaps tidied.
                let mut run = String::new();
                for k in i..=j {
                    run.push_str(&toks[k].text);
                    if toks[k].kind == Tk::Comma && k < j {
                        run.push(' ');
                    }
                }
                cut.push((prev.span.hi as usize, toks[j].span.hi as usize, run));
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    if cut.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for (a, b, run) in cut {
        out.push_str(&src[at..a]);
        out.push_str(&run);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// The token streams of the `~` calls in a logical line, as byte ranges: from
/// the token after the mark to the end of the line, or to the closer of the
/// group the call was written in, whichever is first -- the extent rule of
/// `MACRO-DESIGN.md`. Wrapping an over-long `m~ [1 2 3 …]` put one entry on
/// each line, and a row of ten became a column of ten, silently.
fn tilde_streams(t: &[Token]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for k in 1..t.len() {
        let mark = t[k].kind == Tk::Punct && t[k].text == "~" && t[k - 1].kind == Tk::Ident && t[k - 1].span.hi == t[k].span.lo;
        if !mark || k + 1 >= t.len() {
            continue;
        }
        let mut d = 0i32;
        let mut end = t.len() - 1;
        for j in (k + 1)..t.len() {
            match t[j].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if d < 0 {
                        end = j - 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if end > k {
            // The first token of the stream may still be moved *with* its
            // call; what may not happen is a break between two of its tokens.
            out.push((t[k + 1].span.hi, t[end].span.hi));
        }
    }
    out
}

fn in_stream(streams: &[(u32, u32)], tok: &Token) -> bool {
    streams.iter().any(|&(lo, hi)| tok.span.lo >= lo && tok.span.lo < hi)
}

/// Code width past which a chain of one or two links goes vertical.
pub const CHAIN_WIDTH: usize = 72;
/// A first link stays on the receiver's line when its arrow would sit
/// within this many columns of the line's start; the following links then
/// align under it. A longer receiver stands alone, its links one unit in.
pub const LINK_ALIGN: usize = 12;
/// An argument this wide or wider is long: a call past `CHAIN_WIDTH` goes
/// vertical only when one of its arguments is (the user's rule, 2026-09-29).
pub const LONG_ARG: usize = 20;

/// Whether a token may sit between two arrows of one chain: a method or
/// field name, its arguments (atoms and groups), `$`, `?`, `!`, a turbofish.
/// An operator, `=`, `,`, `;`, `:`, `=>`, `as` ends the chain.
fn chain_token(t: &Token) -> bool {
    match t.kind {
        // A path's head is part of the chain: `crate.server.f x <- await`
        // (H16, Docreview 2026-10-12: with `crate` left out, the receiver
        // began at its `.`, the `=` before it went unseen, and a chain that
        // fit after its `=` was broken on one run and joined on the next).
        Tk::Ident => !is_kw_text(&t.text) || matches!(t.text.as_str(), "self" | "Self" | "crate" | "super"),
        Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::Open(_) | Tk::Close(_) | Tk::Dot | Tk::PathSep | Tk::LArrow => true,
        Tk::Punct => matches!(t.text.as_str(), "$" | "?" | "!" | "&" | "*"),
        _ => false,
    }
}

/// Index just past a turbofish `<..>` opening at `i`, when `toks[i]` is a
/// `<` tight against the name before it; `None` otherwise (a comparison).
fn turbofish_end(toks: &[Token], i: usize) -> Option<usize> {
    // `name<..>`, or Harsh's turbofish `name.<..>` -- `collect.<Vec<String>>$`
    // (a link after it went unbroken: the recursion check, 2026-11-30).
    if toks[i].kind != Tk::Lt || i == 0 || !matches!(toks[i - 1].kind, Tk::Ident | Tk::Dot) || toks[i - 1].span.hi != toks[i].span.lo {
        return None;
    }
    let mut d = 0i32;
    for k in i..toks.len() {
        match toks[k].kind {
            Tk::Lt => d += 1,
            Tk::Gt => {
                d -= 1;
                if d == 0 {
                    return Some(k + 1);
                }
            }
            // `>>` closes two.
            Tk::Punct if toks[k].text == ">>" => {
                d -= 2;
                if d <= 0 {
                    return Some(k + 1);
                }
            }
            Tk::Ident | Tk::Comma | Tk::Dot | Tk::PathSep | Tk::Punct | Tk::Open(_) | Tk::Close(_) => {}
            _ => return None,
        }
    }
    None
}

/// Walk a chain from `i` (just after an arrow, or from its receiver) to the
/// token that ends it: returns (index just past the chain's last token,
/// the arrows met at depth zero).
fn chain_walk(toks: &[Token], from: usize) -> (usize, Vec<usize>) {
    let mut arrows = Vec::new();
    let mut d = 0i32;
    let mut i = from;
    while i < toks.len() {
        let t = &toks[i];
        if t.is_comment() {
            break;
        }
        if d == 0 {
            if let Some(e) = turbofish_end(toks, i) {
                i = e;
                continue;
            }
            if t.kind == Tk::LArrow {
                arrows.push(i);
            } else if !chain_token(t) {
                break;
            }
        }
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                if d == 0 {
                    break;
                }
                d -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    (i, arrows)
}

/// The runs of chained arrows at depth zero: each run is the arrow indices
/// of one chain, in order.
fn chain_runs(toks: &[Token]) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let (end, arrows) = chain_walk(toks, i);
        if !arrows.is_empty() {
            runs.push(arrows);
        }
        i = end.max(i + 1);
    }
    runs
}

/// Index just past the last token of the chain whose last arrow is `last`.
fn chain_end(toks: &[Token], last: usize) -> usize {
    chain_walk(toks, last + 1).0
}

/// Width of the code from the start of the physical line holding `from`
/// to the token before `end`, with every line break inside counted as one
/// space: what the line would measure joined, without its trailing comment.
fn joined_width(src: &str, toks: &[Token], from: usize, end: usize) -> usize {
    let mut w = toks[from].line_start.unwrap_or(0);
    let mut prev_hi: Option<usize> = None;
    for t in &toks[from..end.min(toks.len())] {
        if t.is_comment() {
            break;
        }
        if let Some(ph) = prev_hi {
            let gap = &src[ph..(t.span.lo as usize)];
            w += if gap.contains('\n') { 1 } else { gap.len() };
        }
        w += (t.span.hi - t.span.lo) as usize;
        prev_hi = Some(t.span.hi as usize);
    }
    w
}

/// May the physical lines from `from` to `end` be joined onto one? Not when
/// a comment sits among them, and not when a group inside them spans lines
/// (a paren block, a multi-line argument).
fn joinable(toks: &[Token], from: usize, end: usize) -> bool {
    let slice = &toks[from..end.min(toks.len())];
    if slice.iter().any(|t| t.is_comment()) {
        return false;
    }
    // A group left open (a paren block's header): the chain goes on in the
    // tail; the author's break stays.
    if depth_at(toks, end.min(toks.len())) > 0 {
        return false;
    }
    // A line break inside a group opened in the chain: keep the author's shape.
    let mut d = 0i32;
    for t in slice {
        if t.line_start.is_some() && d > 0 {
            return false;
        }
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            _ => {}
        }
    }
    true
}

/// Does the chain whose first arrow is `first` begin an expression -- its
/// receiver preceded by nothing, `=`, `=>`, a comma or a keyword -- rather
/// than sit inside one as an operand (`a <- x > b <- y`)?
fn chain_starts_expression(toks: &[Token], first: usize) -> bool {
    // Back over the receiver: chain tokens, groups skipped.
    let mut i = first;
    let mut d = 0i32;
    while i > 0 {
        let p = &toks[i - 1];
        match p.kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                if d == 0 {
                    break;
                }
                d -= 1;
            }
            _ if d == 0 && !chain_token(p) => break,
            _ => {}
        }
        i -= 1;
    }
    if i == 0 {
        return true;
    }
    let p = &toks[i - 1];
    matches!(p.kind, Tk::Eq | Tk::FatArrow | Tk::Comma | Tk::Colon | Tk::Semi | Tk::Open(_))
        || (p.kind == Tk::Ident && is_kw_text(&p.text))
        // A closure's body begins after its prototype's closing bar: `|c|`,
        // or `||` written where an expression begins -- after `(`, `,`, `=`,
        // `move` -- never the logical or, whose operands are the author's
        // (Docreview, 0.8.2: `|c| a <- x || c <- name <- f$ <- g$` had each
        // operand's chain broken in place, mid-expression).
        || (p.kind == Tk::Punct && p.text == "|")
        || (p.kind == Tk::Punct && p.text == "||" && {
            let before = (0..(i - 1)).rev().find(|&k| !toks[k].is_comment()).map(|k| &toks[k]);
            before.map_or(true, |b| matches!(b.kind, Tk::Eq | Tk::FatArrow | Tk::Comma | Tk::Colon | Tk::Semi | Tk::Open(_)) || b.is_kw("move") || b.is_kw("return"))
        })
}

/// The first token of the receiver of the chain whose first arrow is `first`.
fn receiver_start(toks: &[Token], first: usize) -> usize {
    let mut i = first;
    let mut d = 0i32;
    while i > 0 {
        let p = &toks[i - 1];
        match p.kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                if d == 0 {
                    break;
                }
                d -= 1;
            }
            _ if d == 0 && !chain_token(p) => break,
            _ => {}
        }
        i -= 1;
    }
    i
}

/// Width of the tokens `from..end` written on one line, with their gaps.
fn span_width(src: &str, toks: &[Token], from: usize, end: usize) -> usize {
    let mut w = 0usize;
    let mut prev_hi: Option<usize> = None;
    for t in &toks[from..end.min(toks.len())] {
        if t.is_comment() {
            break;
        }
        if let Some(ph) = prev_hi {
            let gap = &src[ph..(t.span.lo as usize)];
            w += if gap.contains('\n') { 1 } else { gap.len() };
        }
        w += (t.span.hi - t.span.lo) as usize;
        prev_hi = Some(t.span.hi as usize);
    }
    w
}

/// The first `=` at bracket depth zero.
fn top_level_eq(toks: &[Token]) -> Option<usize> {
    let mut d = 0i32;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Eq if d == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn depth_at(toks: &[Token], i: usize) -> i32 {
    let mut d = 0i32;
    for t in &toks[..i] {
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            _ => {}
        }
    }
    d
}

fn matching_close_from(toks: &[Token], i: usize) -> Option<usize> {
    let mut d = 0i32;
    for k in i..toks.len() {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                d -= 1;
                if d == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// New indentation for each source line (zero-based), or `None` to leave the
/// line exactly as it is (inside a multi-line token, or blank).
struct Plan {
    indent: Vec<Option<usize>>,
}

/// Byte offset of the start of each source line.
fn line_starts(src: &str) -> Vec<usize> {
    let mut v = vec![0usize];
    for (i, b) in src.bytes().enumerate() {
        if b == b'\n' {
            v.push(i + 1);
        }
    }
    v
}

/// Column of a token in the original source, from its byte offset. The first
/// token of a physical line uses the lexer's tab-aware indent instead.
fn orig_col(t: &Token, starts: &[usize]) -> usize {
    if let Some(c) = t.line_start {
        return c;
    }
    let ls = starts.get(t.line.saturating_sub(1)).copied().unwrap_or(0);
    (t.span.lo as usize).saturating_sub(ls)
}

/// Index of the innermost `(` or `[` left open at the end of `toks[..end]`,
/// counted from the start of the slice; `None` when nothing is open or the
/// innermost open bracket is `{`.
fn innermost_open(toks: &[Token], end: usize) -> Option<usize> {
    let mut open: Vec<usize> = Vec::new();
    for (i, t) in toks[..end].iter().enumerate() {
        match t.kind {
            Tk::Open(_) => open.push(i),
            Tk::Close(_) => {
                open.pop();
            }
            _ => {}
        }
    }
    let i = *open.last()?;
    match toks[i].kind {
        Tk::Open('(') | Tk::Open('[') => Some(i),
        _ => None,
    }
}

/// The innermost open bracket of any kind at the end of `toks[..end]`.
fn innermost_open_any(toks: &[Token], end: usize) -> Option<usize> {
    let mut open: Vec<usize> = Vec::new();
    for (i, t) in toks[..end].iter().enumerate() {
        match t.kind {
            Tk::Open(_) => open.push(i),
            Tk::Close(_) => {
                open.pop();
            }
            _ => {}
        }
    }
    open.last().copied()
}

/// Index of the anchor token of the bracket at `open`: the start of the
/// callee path before it (`compute (`, `foo.bar (`, `vec![`), else the
/// bracket itself.
pub(crate) fn anchor_index(toks: &[Token], open: usize) -> usize {
    // `[where ..]` is Harsh's own construct, not an index: the bracket is
    // its anchor, whatever type precedes it.
    if toks.get(open + 1).map_or(false, |t| t.is_kw("where")) {
        return open;
    }
    // Walk back over the callee path, and over the complete groups of the
    // earlier arguments: in `compute (1 + 1) (`, the anchor is `compute`.
    let mut i = open;
    while i > 0 {
        let t = &toks[i - 1];
        let path_part = (t.kind == Tk::Ident && !is_kw_text(&t.text))
            || matches!(t.kind, Tk::Dot | Tk::PathSep)
            || (t.kind == Tk::Punct && (t.text == "!" || t.text == "$"));
        if path_part {
            i -= 1;
            continue;
        }
        if t.kind == Tk::Close(')') {
            if let Some(o) = matching_open(toks, i - 1) {
                if o > 0 && toks[o - 1].kind == Tk::Ident && !is_kw_text(&toks[o - 1].text) && toks[o].line_start.is_none() {
                    i = o;
                    continue;
                }
            }
        }
        break;
    }
    // A reference to a literal, `&[` or `&mut [`, is one construct: it is
    // anchored on its `&` (0.8.1: `const XS: &[T] =` / `&[` put the entries
    // one column past the unit and the `]` under the `[`, one column past
    // the `&` that starts its line -- found in the site's pages).
    if i == open && i > 0 {
        let amp = |k: usize| toks[k].kind == Tk::Punct && toks[k].text == "&";
        if amp(i - 1) {
            i -= 1;
        } else if i > 1 && toks[i - 1].is_kw("mut") && amp(i - 2) {
            i -= 2;
        }
    }
    i
}

/// For every application in the line, each argument's first token mapped
/// to the callee's first token (a path's first segment). From the
/// juxtaposition fixups: `Open` marks the first argument, `Comma` the rest.
fn argument_heads(toks: &[Token], is_header: bool) -> std::collections::HashMap<usize, usize> {
    // An arm's value, `pat =>` / `format! ..`: its calls are the value's, read
    // as an expression of its own (the recursion check, 2026-11-30, c05: an
    // arm's line held no applications for the long-call rule).
    if !is_header {
        let mut d = 0i32;
        let fa = toks.iter().position(|t| {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                _ => {}
            }
            d == 0 && t.kind == Tk::FatArrow
        });
        if let Some(fa) = fa {
            if fa + 1 < toks.len() {
                return argument_heads_of(&toks[(fa + 1)..], false).into_iter().map(|(a, h)| (a + fa + 1, h + fa + 1)).collect();
            }
        }
    }
    argument_heads_of(toks, is_header)
}

fn argument_heads_of(toks: &[Token], is_header: bool) -> std::collections::HashMap<usize, usize> {
    // `f$` is one atom, `f()`, only once `rewrite_dollar` has made its `$` a
    // `()` -- read raw, `unit$` ended the call it was an argument of, and the
    // arguments after it were taken for its own (found 2026-11-30: the
    // long-call rule never saw `println! ".." (a 1) unit$ (b 2) ..` as one
    // call). Read the rewritten tokens and map the answer back.
    if toks.iter().any(|t| t.kind == Tk::Punct && t.text == "$") {
        if let Ok(rt) = crate::juxt::rewrite_dollar(toks) {
            if rt.len() != toks.len() {
                let mut back = Vec::with_capacity(rt.len());
                let mut j = 0;
                for (i, t) in toks.iter().enumerate() {
                    if t.kind == Tk::Punct && t.text == "$" && rt.get(j).map_or(false, |r| r.dollar && r.kind == Tk::Open('(')) {
                        back.push(i);
                        back.push(i);
                        j += 2;
                    } else {
                        back.push(i);
                        j += 1;
                    }
                }
                if back.len() == rt.len() {
                    return argument_heads_raw(&rt, is_header).into_iter().map(|(a, h)| (back[a], back[h])).collect();
                }
            }
        }
    }
    argument_heads_raw(toks, is_header)
}

fn argument_heads_raw(toks: &[Token], is_header: bool) -> std::collections::HashMap<usize, usize> {
    let mut out = std::collections::HashMap::new();
    let jx = crate::juxt::fixups(toks, true, is_header);
    // Group the fixups: each Open begins an argument list whose head is the
    // atom right before it; every Comma until the matching Close belongs to it.
    let mut head_of_open: Vec<(usize, usize)> = Vec::new(); // (open index, head)
    for (i, j) in &jx {
        if let crate::juxt::Jx::Open = j {
            let h = (0..*i).rev().find(|&k| !toks[k].is_comment());
            if let Some(mut h) = h {
                // A macro's bang, then back over a path: `a.b.c!`.
                if h > 0 && toks[h].kind == Tk::Punct && toks[h].text == "!" {
                    h -= 1;
                }
                while h >= 2 && matches!(toks[h - 1].kind, Tk::Dot | Tk::PathSep) && toks[h - 2].kind == Tk::Ident {
                    h -= 2;
                }
                head_of_open.push((*i, h));
                out.insert(*i, h);
            }
        }
    }
    for (i, j) in &jx {
        if let crate::juxt::Jx::Comma = j {
            // The nearest Open before it whose list is still open at `i`.
            let mut best: Option<usize> = None;
            for &(o, h) in head_of_open.iter().rev() {
                if o < *i {
                    // Is `i` inside the argument list that starts at `o`?
                    let mut depth = 0i32;
                    let mut inside = true;
                    for k in o..*i {
                        match toks[k].kind {
                            Tk::Open(_) => depth += 1,
                            Tk::Close(_) => {
                                depth -= 1;
                                if depth < 0 {
                                    inside = false;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if inside && depth == 0 {
                        best = Some(h);
                        break;
                    }
                }
            }
            if let Some(h) = best {
                out.insert(*i, h);
            }
        }
    }
    out
}

/// The token index just past the atom that starts at `a`: a group to its
/// closer, else the token itself (and a following `$`).
fn extent_end(toks: &[Token], a: usize) -> usize {
    if let Tk::Open(_) = toks[a].kind {
        if let Some(c) = matching_close_from(toks, a) {
            return c + 1;
        }
        return toks.len();
    }
    let mut e = a + 1;
    while e < toks.len() && ((toks[e].kind == Tk::Punct && toks[e].text == "$") || matches!(toks[e].kind, Tk::Dot | Tk::PathSep) || (e > 0 && matches!(toks[e - 1].kind, Tk::Dot | Tk::PathSep) && toks[e].kind == Tk::Ident)) {
        e += 1;
    }
    e
}

/// A token's source column.
fn orig_col_of(src: &str, toks: &[Token], i: usize) -> usize {
    let lo = toks[i].span.lo as usize;
    let line_start = src[..lo].rfind('\n').map(|p| p + 1).unwrap_or(0);
    lo - line_start
}

/// The first arrow of the chain the arrow at `a` belongs to: back over the
/// chain's tokens (groups skipped) to the receiver's start, then forward
/// to the first arrow.
fn chain_first_arrow(toks: &[Token], a: usize) -> usize {
    let recv = receiver_start(toks, a);
    let mut d = 0i32;
    let mut k = recv;
    while k <= a {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::LArrow if d == 0 => return k,
            _ => {}
        }
        k += 1;
    }
    a
}

/// Index of the first `<-` at bracket depth zero in the logical line.
fn first_arrow(toks: &[Token]) -> Option<usize> {
    let mut d = 0usize;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d = d.saturating_sub(1),
            Tk::LArrow if d == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// A Rust keyword: never part of a callee path.
fn is_kw_text(s: &str) -> bool {
    crate::rules::is_keyword(s)
        || crate::rules::BLOCK_KEYWORDS.contains(&s)
        || crate::rules::ALWAYS_SEMI.contains(&s)
        || crate::rules::MODIFIERS.contains(&s)
        || matches!(s, "do" | "macro_rules" | "loop" | "break" | "continue" | "ref" | "mut" | "dyn" | "self" | "Self" | "super" | "crate")
}

/// One open block, as the walk sees it.
struct Frame {
    /// Indent of the header in the original source: structure is read from
    /// the source's own columns.
    header_orig: usize,
    /// Original and new column of the construct that opened the block (the
    /// `if` of `let x = if c:`): an `else` at that column belongs to it.
    opener_orig: usize,
    opener_new: usize,
    /// Where the body's lines go.
    body_new: usize,
    /// New column of the header's innermost open bracket's anchor, for the
    /// `)` tail of a paren block.
    anchor_new: Option<usize>,
    /// The column a chain link continuing the header's statement takes,
    /// once the paren block has closed.
    chain_new: Option<usize>,
    /// New column of the header's innermost open `(` when it starts its
    /// line -- an argument listed beneath its callee: the next argument,
    /// after the `)` that ends this one, goes under it.
    paren_new: Option<usize>,
}

fn plan(src: &str, lines: &[Line]) -> Plan {
    let n_lines = src.lines().count() + 1;
    let mut indent: Vec<Option<usize>> = vec![None; n_lines + 1];
    let starts = line_starts(src);
    let mut stack: Vec<Frame> = Vec::new();
    // The frame the last tail line closed.
    let mut closed: Option<Frame>;

    for (li, l) in lines.iter().enumerate() {
        if l.toks.is_empty() {
            continue;
        }
        // The next line with tokens: deeper, and not merged into this one by
        // the layout, it is this line's body -- a header that opens by its
        // grammar, not its tokens: a record variant's bare name in an enum
        // (found 2026-10-06; the plan moved its fields out to the variants'
        // column, and Rule 0 refused it, silently until 0.7.0).
        let next_deeper = lines[(li + 1)..].iter().find(|n| !n.toks.is_empty()).map_or(false, |n| n.indent > l.indent);
        // Close blocks this line has stepped out of.
        closed = None;
        while let Some(f) = stack.last() {
            if l.indent <= f.header_orig {
                closed = stack.pop();
            } else {
                break;
            }
        }
        // An `else` at the column of the `if` that opened the block it
        // follows -- `let x = if c:` puts that `if` mid-line -- closes the
        // block and sits under the `if`.
        let is_else = l.toks.first().map_or(false, |t| t.is_kw("else"));
        let mut else_col: Option<usize> = None;
        // An `else` inherits the anchor of the `if` it continues: the `)`
        // that closes a group opened around them both finds it there.
        let mut inherited_anchor: Option<usize> = None;
        let mut inherited_paren: Option<usize> = None;
        if is_else {
            if let Some(f) = closed.as_ref().filter(|f| f.opener_orig == l.indent) {
                else_col = Some(f.opener_new);
                inherited_anchor = f.anchor_new;
                inherited_paren = f.paren_new;
            } else if let Some(f) = stack.last() {
                if f.opener_orig == l.indent && f.opener_orig > f.header_orig {
                    else_col = Some(f.opener_new);
                    inherited_anchor = f.anchor_new;
                    inherited_paren = f.paren_new;
                    stack.pop();
                }
            }
        }

        // The column of the logical line's first physical line.
        // A `)` tail closes the paren block whose header holds its `(`: the
        // nearest frame with an anchor, which may sit under an `if`/`else`
        // frame opened inside the group. Pop through it.
        if l.tail_of_block {
            if closed.as_ref().map_or(true, |f| f.anchor_new.is_none()) {
                if let Some(pos) = stack.iter().rposition(|f| f.anchor_new.is_some()) {
                    let f = stack.remove(pos);
                    stack.truncate(pos);
                    closed = Some(f);
                }
            }
        }
        let first_new = if let Some(c) = else_col {
            c
        } else if l.tail_of_block && l.toks.first().map_or(false, |t| t.line_start.is_none()) {
            // The `)` ended the body's last line (the compact form); the
            // tail's own first line is a chain link, at the chain column.
            // A link continues the header's chain; anything else is the
            // next argument of the split call, one unit past its callee.
            let link = l.toks.iter().find(|t| t.line_start.is_some()).map_or(true, |t| t.kind == Tk::LArrow);
            match closed.as_ref() {
                Some(f) if !link && f.paren_new.is_some() => f.paren_new.unwrap(),
                _ => closed.as_ref().and_then(|f| f.chain_new).unwrap_or_else(|| stack.last().map_or(0, |f| f.body_new)),
            }
        } else if l.tail_of_block {
            closed.as_ref().and_then(|f| f.anchor_new).unwrap_or_else(|| stack.last().map_or(0, |f| f.body_new))
        } else {
            stack.last().map_or(0, |f| f.body_new)
        };

        if std::env::var("HRS_FMT_DEBUG").is_ok() {
            eprintln!("line indent={} tail={} else={:?} first_new={} stack={:?}", l.indent, l.tail_of_block, else_col, first_new, stack.iter().map(|f| (f.header_orig, f.opener_orig, f.body_new)).collect::<Vec<_>>());
        }
        // Comment-only lines before it take its column.
        for c in &l.comments {
            if c.line_start.is_some() {
                set(&mut indent, c.line, first_new);
            }
        }

        // Physical lines of this logical line, in order.
        let phys: Vec<usize> = l.toks.iter().enumerate().filter(|(_, t)| t.line_start.is_some()).map(|(i, _)| i).collect();
        // New column of every token, filled in as its physical line is placed.
        let mut new_col: Vec<usize> = vec![0; l.toks.len()];
        let place = |from: usize, to: usize, new_indent: usize, indent: &mut Vec<Option<usize>>, new_col: &mut Vec<usize>| {
            let t0 = &l.toks[from];
            let orig_indent = t0.line_start.unwrap_or(0);
            set(indent, t0.line, new_indent);
            for k in from..to {
                let oc = orig_col(&l.toks[k], &starts);
                new_col[k] = (new_indent + oc).saturating_sub(orig_indent);
            }
        };
        let mut prev_new: Option<usize> = None;
        // Continuation lines keep their relative nesting: a line the author
        // indented past the previous continuation goes one unit past it.
        let mut cont_stack: Vec<(usize, usize)> = Vec::new(); // (orig indent, new col)
        // The column a chain link takes in this statement, for the tail.
        let link_col = |toks: &[Token], new_col: &[usize], start: usize, first_new: usize| -> usize {
            match first_arrow(toks) {
                Some(a) if a < start && (toks[a].line_start.is_some() || !receiver_is_long(toks, a)) => new_col[a],
                Some(a) if a < start => {
                    let ls = (0..=a).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
                    new_col[kw_value_start(toks, ls).unwrap_or(ls)] + UNIT
                }
                // This link is the chain's first arrow: one unit past the
                // receiver's line (the line of the token before it).
                _ if start > 0 => {
                    let ls = (0..start).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
                    new_col[kw_value_start(toks, ls).unwrap_or(ls)] + UNIT
                }
                _ => first_new + UNIT,
            }
        };
        let tail_link = if l.tail_of_block { closed.as_ref().and_then(|f| f.chain_new) } else { None };
        // Arguments listed beneath their callee: every argument start of
        // every application in the line, with its callee's first token.
        let arg_heads = argument_heads(&l.toks, layout::opens(&l.toks).is_some());
        for (p, &start) in phys.iter().enumerate() {
            let end = phys.get(p + 1).copied().unwrap_or(l.toks.len());
            let col = if p == 0 {
                first_new
            } else {
                let t = &l.toks[start];
                let orig_indent = t.line_start.unwrap_or(0);
                match innermost_open_any(&l.toks, start) {
                    // Inside a brace: Rust's. Keep the line's shape relative
                    // to the previous physical line.
                    Some(o) if l.toks[o].kind == Tk::Open('{') => {
                        let prev_start = phys[p - 1];
                        let prev_orig = l.toks[prev_start].line_start.unwrap_or(0);
                        (prev_new.unwrap_or(0) as isize + orig_indent as isize - prev_orig as isize).max(0) as usize
                    }
                    // Inside an open `[`, past its first entry: under that
                    // entry. A bracket holds data -- an array, a matrix's
                    // rows -- and its lines are siblings, not arguments of
                    // the first one: `m~ [1 2 3` / `4 5 6]` put the second
                    // row one unit past `1`, as if `4` were an argument of
                    // it, and rows written beneath `m~ [` became a staircase
                    // (the user's rule, from his own Julia layout,
                    // 2026-09-21). Parens keep the rule below.
                    // `[where …]` is a clause, not data: its bounds keep
                    // the unit indent.
                    Some(o) if l.toks[o].kind == Tk::Open('[')
                        && o + 1 < start
                        && !l.toks[o + 1].is_kw("where")
                        && !matches!(t.kind, Tk::Close(_))
                        && innermost_open(&l.toks, start) == Some(o)
                        // An item's line, not a call's argument inside one --
                        // in an array that lists items with commas; a matrix's
                        // rows (`m~ [1 2 3` / `4 5 6]`) align as they are.
                        && (!matching_close_from(&l.toks, o).map_or(false, |c| is_tuple(&l.toks, o, c))
                            || (0..start).rev().find(|&k| !l.toks[k].is_comment()).map_or(false, |p| l.toks[p].kind == Tk::Comma || p == o)) =>
                    {
                        new_col[o + 1]
                    }
                    // A tuple's items, and a `use` group's: under the first
                    // (the user's ruling, 2026-11-30).
                    Some(o) if l.toks[o].kind == Tk::Open('(')
                        && o + 1 < start
                        && !matches!(t.kind, Tk::Close(_))
                        && innermost_open(&l.toks, start) == Some(o)
                        && matching_close_from(&l.toks, o).map_or(false, |c| is_tuple(&l.toks, o, c))
                        // A line that starts an item -- after the tuple's own
                        // comma; a call's arguments inside an item go past
                        // their callee (the recursion check, 2026-11-30).
                        && (0..start).rev().find(|&k| !l.toks[k].is_comment()).map_or(false, |p| l.toks[p].kind == Tk::Comma || p == o) =>
                    {
                        new_col[o + 1]
                    }
                    // A folded `use` group: `.(` under the path's first dot.
                    None if t.kind == Tk::Dot && l.toks.iter().take(4).any(|x| x.is_kw("use")) => {
                        let fd = (0..start).find(|&k| l.toks[k].kind == Tk::Dot).unwrap_or(start);
                        new_col[fd]
                    }
                    _ => {
                        if matches!(t.kind, Tk::Close(_)) {
                            // A closer first on its line: under its anchor.
                            match matching_open(&l.toks, start) {
                                Some(o) => new_col[anchor_index(&l.toks, o)],
                                None => first_new,
                            }
                        } else if let Some(f) = t.is_kw("else").then(|| (0..start).rev().find(|&k| l.toks[k].is_kw("if") && depth_at(&l.toks, k) == depth_at(&l.toks, start))).flatten() {
                            // An inline `if`'s `else` on the next line: under
                            // its `if`, wherever the `if` stands -- `return
                            // if c: a` / `else: b` (rule 4; 2026-12-01).
                            new_col[f]
                        } else if let Some(&h) = arg_heads.get(&start) {
                            // An argument first on its line: one unit past
                            // its callee (the arguments-beneath-the-callee
                            // rule), inside a group or not.
                            new_col[h] + UNIT
                        } else if t.kind == Tk::LArrow && innermost_open(&l.toks, start).is_some() {
                            // A link first on its line inside a group: its own
                            // chain's rule -- under the chain's first arrow
                            // when the receiver is short, one unit past the
                            // receiver's line when long.
                            let fa = chain_first_arrow(&l.toks, start);
                            if fa < start && (l.toks[fa].line_start.is_some() || !receiver_is_long(&l.toks, fa)) {
                                new_col[fa]
                            } else {
                                // The receiver's line: the one before the
                                // first arrow, which may stand on its own
                                // line by now (H16, Docreview 2026-10-12:
                                // `Some (PathBuf.from home` / `<- join …`
                                // found the arrow's own line, not yet placed,
                                // and put the links at column 0 + 4).
                                let ls = (0..fa).rev().find(|&k| l.toks[k].line_start.is_some()).unwrap_or(0);
                                new_col[ls] + UNIT
                            }
                        } else if let Some(o) = innermost_open(&l.toks, start) {
                            // Inside an open group: one unit past the anchor.
                            new_col[anchor_index(&l.toks, o)] + UNIT
                        } else if t.kind == Tk::LArrow {
                            // A chain link: under the first arrow when it
                            // starts its line or follows a single name; one
                            // unit past the receiver's line when the receiver
                            // is longer. After a paren block's `)`, the
                            // header's chain column.
                            match tail_link {
                                Some(c) => c,
                                None => link_col(&l.toks, &new_col, start, first_new),
                            }
                        } else {
                            // A plain continuation: one unit past the
                            // statement, or past the continuation it nests in.
                            while cont_stack.last().map_or(false, |&(o, _)| o >= orig_indent) {
                                cont_stack.pop();
                            }
                            let col = cont_stack.last().map_or(first_new + UNIT, |&(_, c)| c + UNIT);
                            cont_stack.push((orig_indent, col));
                            col
                        }
                    }
                }
            };
            place(start, end, col, &mut indent, &mut new_col);
            prev_new = Some(col);
        }

        // Does this line open a block -- by its tokens, or by its grammar?
        if layout::opens(&l.toks).is_some() || (next_deeper && !l.tail_of_block && innermost_open(&l.toks, l.toks.len()).is_none()) {
            let last_phys = *phys.last().unwrap_or(&0);
            let opener_idx = opener_token(&l.toks).unwrap_or(last_phys);
            let opener_new = new_col[opener_idx];
            let anchor_new = match literal_argument(&l.toks) {
                // A literal argument's `)` stands under its `(`.
                Some(o) => Some(new_col[o]),
                None => innermost_open(&l.toks, l.toks.len()).map(|i| new_col[anchor_index(&l.toks, i)]).or(inherited_anchor),
            };
            let opener_orig = orig_col(&l.toks[opener_idx], &starts);
            let chain_new = if innermost_open(&l.toks, l.toks.len()).is_some() {
                Some(tail_link.unwrap_or_else(|| link_col(&l.toks, &new_col, l.toks.len(), first_new)))
            } else {
                None
            };
            stack.push(Frame {
                header_orig: l.indent,
                opener_orig,
                opener_new: new_col[opener_idx],
                body_new: first_new_body(opener_new),
                anchor_new,
                chain_new,
                paren_new: innermost_open(&l.toks, l.toks.len()).filter(|&i| starts_an_item(&l.toks, i)).map(|i| new_col[i]).or(inherited_paren),
            });
        }
    }
    Plan { indent }
}

/// Does the `(` at `i` start an argument listed beneath its callee (first
/// on its line) or an item of a tuple or an array (after its opener or a
/// comma)? The next item, after the `)` that ends this one, goes under it.
fn starts_an_item(toks: &[Token], i: usize) -> bool {
    toks[i].kind == Tk::Open('(') && (toks[i].line_start.is_some() || (i > 0 && matches!(toks[i - 1].kind, Tk::Open('[') | Tk::Open('(') | Tk::Comma)))
}

/// The column a block's body indents from: one unit past this. It is the
/// start of the physical line holding the construct that opened the block --
/// `let guess = match n:` indents from `let`, `let sign =` / `if n > 0:`
/// from the `if` line, `fn f ..` / `[where ..]:` from the `fn` line, a
/// `=>` arm from itself. One exception, decided for the editor and kept: a
/// block opened inside a group on the same line as its `(` -- the compact
/// `<- map (|x|:` -- indents from the construct after the `(`.
fn opener_token(toks: &[Token]) -> Option<usize> {
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    let &colon = sig.last()?;
    let line_start_of = |i: usize| (0..=i).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
    // A block value on a `return` or `break` line -- `return LiveData\`,
    // `return if c:`, `break match k\` -- stays there (the user's ruling,
    // 2026-12-01), so its body is indented relative to its own header: the
    // literal's name, the `if`, the `match`.
    if let Some(v) = kw_value_start(toks, line_start_of(colon)) {
        if v < colon && (toks[v].kind == Tk::Ident) && depth_at(toks, v) == 0 {
            let value_is_head = match toks[colon].kind {
                Tk::Backslash => (v..colon).all(|k| matches!(toks[k].kind, Tk::Ident | Tk::Dot | Tk::PathSep | Tk::Lt | Tk::Gt) || toks[k].is_kw("match")) || toks[v].is_kw("match"),
                Tk::Colon => crate::rules::BLOCK_KEYWORDS.contains(&toks[v].text.as_str()) || toks[v].is_kw("do"),
                _ => false,
            };
            if value_is_head {
                return Some(v);
            }
        }
    }
    if toks[colon].kind != Tk::Colon {
        // A `match`'s arms, opened by `\`, belong under the `match` -- not
        // under the last line of a chain broken before the `\` (`match v` /
        // `<- iter$` / `<- max$\`; a layout bug found 2026-09-29, fixed
        // 2026-10-04).
        if toks[colon].kind == Tk::Backslash {
            let mut d = 0i32;
            for k in (0..colon).rev() {
                match toks[k].kind {
                    Tk::Close(_) => d += 1,
                    Tk::Open(_) => d -= 1,
                    _ => {}
                }
                // Only a `match` that starts its own line: mid-line (an
                // arm's value, `p => match x\`), the line's start stays the
                // reference, as before.
                if d == 0 && toks[k].is_kw("match") {
                    if toks[k].line_start.is_some() && line_start_of(colon) != k {
                        return Some(k);
                    }
                    break;
                }
            }
        }
        // A literal passed as an argument, `push (Card\`: its fields go one
        // unit past the literal's name, and its `)` under its `(` (the
        // user's ruling, 2026-10-13).
        if let Some(o) = literal_argument(toks) {
            return Some(o + 1);
        }
        // A literal that opens inside a group left open on its line -- a
        // closure's body, `<- map (|c| Dtc\` -- likewise: fields one unit
        // past its name (the user's ruling, 2026-11-29, F2).
        if toks[colon].kind == Tk::Backslash && colon > 0 {
            let mut h = colon;
            while h > 0 && matches!(toks[h - 1].kind, Tk::Ident | Tk::Dot | Tk::PathSep) && toks[h - 1].line_start.is_none() {
                h -= 1;
            }
            let after_params = h > 0 && toks[h - 1].kind == Tk::Punct && toks[h - 1].text == "|";
            if h < colon && after_params && innermost_open(toks, h).is_some() {
                return Some(h);
            }
        }
        return Some(line_start_of(colon));
    }
    // Opened inside a group on this line?
    let mut d = 0i32;
    let mut i = colon;
    while i > 0 {
        i -= 1;
        match toks[i].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                d -= 1;
                if d < 0 {
                    let mut c = i + 1;
                    // `(move ||:` -- `move` is a modifier; the closure's
                    // header is its `||` (the user's ruling, 2026-11-30).
                    if toks.get(c).map_or(false, |t| t.is_kw("move") && t.line_start.is_none())
                        && toks.get(c + 1).map_or(false, |t| t.kind == Tk::Punct && t.text.starts_with('|') && t.line_start.is_none())
                    {
                        c += 1;
                    }
                    return Some(if toks.get(c).map_or(true, |t| t.line_start.is_some()) { line_start_of(c.min(toks.len() - 1)) } else { c });
                }
            }
            _ => {}
        }
    }
    // A closure prototype before the colon: its line.
    if colon > 0 && toks[colon - 1].kind == Tk::Punct && toks[colon - 1].text.ends_with('|') {
        return Some(line_start_of(colon - 1));
    }
    // The first block keyword at depth zero, from the front: its line.
    let mut d = 0i32;
    for &k in &sig {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Ident if d == 0 => {
                let kw = toks[k].text.as_str();
                if kw == "do" || kw == "macro_rules" || crate::rules::BLOCK_KEYWORDS.contains(&kw) {
                    return Some(line_start_of(k));
                }
            }
            _ => {}
        }
    }
    Some(line_start_of(colon))
}

/// A line ending in a literal passed as an argument, `cards <- push (Card\`
/// or `(P.<i32>\`: the index of the `(` that isolates it, when the literal's
/// head is all the group holds so far.
fn literal_argument(toks: &[Token]) -> Option<usize> {
    let last = (0..toks.len()).rev().find(|&i| !toks[i].is_comment())?;
    if toks[last].kind != Tk::Backslash {
        return None;
    }
    let o = innermost_open(toks, last)?;
    if toks[o].kind != Tk::Open('(') || o + 1 >= last {
        return None;
    }
    // A path, its generic list included: a comma only inside `<…>`, so
    // `(a, Card\` is a tuple, not a literal argument.
    let mut angle = 0i32;
    let head = ((o + 1)..last).all(|k| {
        let t = &toks[k];
        match t.kind {
            Tk::Lt => {
                angle += 1;
                true
            }
            Tk::Gt => {
                angle -= 1;
                angle >= 0
            }
            Tk::Comma => angle > 0,
            Tk::Dot | Tk::PathSep => true,
            Tk::Ident => !is_kw_text(&t.text),
            _ => false,
        }
    });
    (head && angle == 0).then_some(o)
}

/// Is the receiver of the arrow at `a` -- what stands between the start of
/// its physical line (or the last `=`) and the arrow -- longer than
/// `LINK_ALIGN`? Then its links do not align under the arrow but hang one
/// unit in from the receiver's line.
fn receiver_is_long(toks: &[Token], a: usize) -> bool {
    // What alignment costs is the arrow's column from where its chain's
    // line begins: the physical line's start (or the `=` on it) for a chain
    // at depth zero -- `for (i, w) in words <- iter$` counts the `for` --
    // and the chain's own receiver for one inside a group.
    let from = if innermost_open(toks, a).is_some() {
        receiver_start(toks, a)
    } else {
        let ls = (0..=a).rev().find(|&k| toks[k].line_start.is_some()).unwrap_or(0);
        // `return` and `break` stand where `=` stands: the value is measured
        // from its own start (the user's ruling, 2026-12-01).
        kw_value_start(toks, ls).filter(|&v| v <= a)
            .or_else(|| (ls..a).rev().find(|&k| toks[k].kind == Tk::Eq).map(|k| k + 1))
            .unwrap_or(ls)
    };
    let lo = toks[from..a].iter().find(|t| !t.is_comment()).map(|t| t.span.lo);
    match lo {
        Some(lo) => (toks[a].span.lo - lo) as usize > LINK_ALIGN,
        None => true,
    }
}

/// The physical line starting at `ls` begins with `return`, `break` or
/// `break 'label`: where its value starts. The value stays on that line
/// (the user's ruling, 2026-12-01: a bare `return` returns nothing), and a
/// long receiver's links go one unit past the value, not past the line.
fn kw_value_start(toks: &[Token], ls: usize) -> Option<usize> {
    let k = (ls..toks.len()).find(|&k| !toks[k].is_comment())?;
    if !(toks[k].is_kw("return") || toks[k].is_kw("break")) {
        return None;
    }
    let mut v = k + 1;
    if toks[k].is_kw("break") && toks.get(v).map_or(false, |x| x.kind == Tk::Lifetime) {
        v += 1;
    }
    (v < toks.len() && toks[v].line_start.is_none()).then_some(v)
}

/// Where a block's body goes: one unit past the opener.
fn first_new_body(opener_new: usize) -> usize {
    opener_new + UNIT
}

/// The `(` / `[` / `{` closed by the closer at `i`.
fn matching_open(toks: &[Token], i: usize) -> Option<usize> {
    let mut d = 0i32;
    let mut k = i;
    loop {
        match toks[k].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                d -= 1;
                if d == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
        if k == 0 {
            return None;
        }
        k -= 1;
    }
}

fn set(indent: &mut Vec<Option<usize>>, line_1based: usize, col: usize) {
    if line_1based == 0 {
        return;
    }
    let i = line_1based - 1;
    if i >= indent.len() {
        indent.resize(i + 1, None);
    }
    indent[i] = Some(col);
}

fn emit(src: &str, plan: &Plan) -> String {
    let mut out = String::with_capacity(src.len() + 16);
    for (i, line) in src.split('\n').enumerate() {
        let body = line.trim_end();
        match plan.indent.get(i).copied().flatten() {
            Some(col) if !body.trim().is_empty() => {
                for _ in 0..col {
                    out.push(' ');
                }
                out.push_str(body.trim_start());
            }
            // A line inside a multi-line token is not the formatter's; a
            // blank line loses its trailing whitespace.
            None if !line.trim().is_empty() => out.push_str(line),
            _ => out.push_str(body),
        }
        out.push('\n');
    }
    // One newline at the end of the file, no more.
    while out.ends_with("\n\n") {
        out.pop();
    }
    if out == "\n" {
        out.clear();
    }
    out
}

/// The layout of `&` (the user's convention, 2026-10-06): a reference is
/// tight, `&arg`, `&mut arg`; bit-and is spaced, `a & b`. Which one a `&` is
/// follows from the token before it, as the transpiler reads it: an operand
/// -- a name, a literal, a closing bracket, a tuple index -- makes it
/// bit-and, unless that name is a constructor (`Some &x`). Only the spaces
/// beside a `&` on its own line change; Rule 0 checks the Rust is the same.
fn amp_layout(src: &str) -> String {
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    let ctors = crate::juxt::declared_constructors(&toks);
    let is_ctor = |n: &str| matches!(n, "Some" | "Ok" | "Err") || ctors.iter().any(|c| c == n);
    let sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
    let mut edits: Vec<(usize, usize, &str)> = Vec::new();
    let same_line_gap = |a: usize, b: usize| a <= b && src[a..b].chars().all(|c| c == ' ' || c == '\t');
    for k in 0..sig.len() {
        let t = sig[k];
        if !(t.kind == Tk::Punct && t.text == "&") {
            continue;
        }
        let prev = if k > 0 { Some(sig[k - 1]) } else { None };
        // A `&` that starts its line begins an expression: a reference,
        // whatever ended the line before.
        let starts_line = prev.map_or(true, |p| src[(p.span.hi as usize)..(t.span.lo as usize)].contains('\n'));
        let operand = !starts_line && prev.map_or(false, |p| match p.kind {
            Tk::Ident => !crate::rules::is_keyword(&p.text) && !is_ctor(&p.text),
            Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::TupleIdx => true,
            Tk::Close(')') | Tk::Close(']') => true,
            _ => p.text == "$",
        });
        let (lo, hi) = (t.span.lo as usize, t.span.hi as usize);
        let next = sig.get(k + 1).map(|n| n.span.lo as usize);
        // Since 2026-12-02 the spaces beside a `&` carry meaning: after an
        // operand, `a &b` passes a reference (`a(&b)`), `a & b` is bit-and.
        // Only a `&` already tight against the operand before it, `a& b`, is
        // bit-and to respace; `a &b` is left as written.
        let tight_before = prev.map_or(false, |p| p.span.hi == t.span.lo);
        if operand && !tight_before {
            continue;
        }
        if operand {
            let p = prev.unwrap().span.hi as usize;
            if same_line_gap(p, lo) && &src[p..lo] != " " {
                edits.push((p, lo, " "));
            }
            if let Some(n) = next {
                if same_line_gap(hi, n) && &src[hi..n] != " " {
                    edits.push((hi, n, " "));
                }
            }
        } else if let Some(n) = next {
            if same_line_gap(hi, n) && hi < n {
                edits.push((hi, n, ""));
            }
        }
    }
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort();
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for (a, b, w) in edits {
        if a < at {
            continue;
        }
        out.push_str(&src[at..a]);
        out.push_str(w);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// The `if` whose block a header line opens, mid-line -- after `=`, `=>`,
/// `return`, `break` (`true`: it moves to its own line) or inside a group,
/// `(if c:` (`false`: it stays) -- or None.
fn if_header(lt: &[&lex::Token]) -> Option<(usize, bool)> {
    let last = lt.last()?;
    if last.kind != Tk::Colon || lt.len() < 3 {
        return None;
    }
    // The last `if` on the line, the line's `:` its own: nothing after it
    // opens another block or an inline branch.
    let k = (1..(lt.len() - 1)).rev().find(|&k| lt[k].is_kw("if"))?;
    let rest = &lt[(k + 1)..(lt.len() - 1)];
    if rest.iter().any(|x| matches!(x.text.as_str(), "match" | "for" | "while" | "loop" | "do") || x.kind == Tk::Colon) {
        return None;
    }
    let mut d = 0i32;
    for x in rest {
        match x.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            _ => {}
        }
        if d < 0 {
            return None;
        }
    }
    if d != 0 {
        return None;
    }
    let p = lt[k - 1];
    let mut depth = 0i32;
    for x in &lt[..k] {
        match x.kind {
            Tk::Open(_) => depth += 1,
            Tk::Close(_) => depth -= 1,
            _ => {}
        }
    }
    // After `return` or `break` the `if` stays on the line (the user's
    // ruling, 2026-12-01: a bare `return` returns nothing): it is mid-line.
    let after = depth == 0 && matches!(p.kind, Tk::Eq | Tk::FatArrow);
    // Anywhere else mid-line -- `(if`, `|c| if`, `+= if`, `x + if`, `(a, if`
    // -- it stays where it is, its `else` under it and its bodies past it:
    // the rule holds whatever the nesting (the user's, 2026-11-29). An
    // `else if` is its chain's own line.
    if after {
        Some((k, true))
    } else if !p.is_kw("else") {
        Some((k, false))
    } else {
        None
    }
}

/// An `if`/`else` value with block branches starts its own line (the user's
/// ruling, 2026-11-29): after `=`, `=>`, `return` or `break`, the `if` goes
/// one unit in on the next line, every `else` of its chain under it, each
/// branch's body one unit past them -- the body indented relative to its
/// header, wherever the construct is moved. `let x = if c: 1 else: 2`, on
/// one line, is left. Rule 0 checks the result like any other change.
fn if_value_own_line(src: &str) -> String {
    let lines: Vec<&str> = src.split('\n').collect();
    let Ok(toks) = lex::lex(src) else { return src.to_string() };
    // Lines that begin inside a multi-line token (a string) or a DSL body:
    // moving them would change what they hold. An `if` whose lines include
    // one is left as it is.
    let frozen: std::collections::HashSet<usize> = {
        let mut f = std::collections::HashSet::new();
        let dz = crate::dslzone::zones(src);
        let probe = if dz.is_empty() { src.to_string() } else { crate::dslzone::blank_out(src, &dz) };
        if let Ok(ts) = lex::lex(&probe) {
            for t in &ts {
                let n = t.text.matches('\n').count();
                if n == 0 {
                    continue;
                }
                // The 0-based line the token starts on, from its offset.
                let start = probe[..(t.span.lo as usize).min(probe.len())].matches('\n').count();
                for k in 1..=n {
                    f.insert(start + k);
                }
            }
        }
        for z in &dz {
            let first = src[..z.open].matches('\n').count();
            let last = src[..=z.close.min(src.len() - 1)].matches('\n').count();
            for k in (first + 1)..=last {
                f.insert(k);
            }
        }
        f
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    let blank_or_comment = |l: &str| l.trim().is_empty() || l.trim_start().starts_with("//");
    // Physical line (0-based) -> its significant tokens.
    let mut by_line: Vec<Vec<&lex::Token>> = vec![Vec::new(); lines.len() + 1];
    for t in toks.iter().filter(|t| !t.is_comment()) {
        if t.line >= 1 && t.line <= lines.len() {
            by_line[t.line - 1].push(t);
        }
    }
    let line_lo: Vec<usize> = {
        let mut v = vec![0];
        for l in &lines {
            v.push(v.last().unwrap() + l.len() + 1);
        }
        v
    };
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut i = 0;
    while i < lines.len() {
        let lt = &by_line[i];
        // The header: `.. = if c:` / `p => if c:` / `return if c:` /
        // `break if c:`, ending with the `if`'s `:` at depth zero.
        let Some((k, split)) = if_header(lt) else {
            i += 1;
            continue;
        };
        let l_ind = indent(lines[i]);
        let if_col = lt[k].span.lo as usize - line_lo[i];
        // Moved to its own line one unit in, or (inside a group) where it is.
        let new_if = if split { l_ind + UNIT } else { if_col };
        // The chain: bodies deeper than the header line; `else` lines at the
        // header's column (the old placement) or under the `if`.
        let mut j = i + 1;
        let mut parts: Vec<(usize, bool)> = Vec::new(); // (line, is_else)
        while j < lines.len() {
            if blank_or_comment(lines[j]) {
                parts.push((j, false));
                j += 1;
                continue;
            }
            let ind = indent(lines[j]);
            let is_else = by_line[j].first().map_or(false, |t| t.is_kw("else"));
            if is_else && (ind == l_ind || ind == if_col) {
                parts.push((j, true));
            } else if ind > l_ind && ind != if_col || (ind > if_col) {
                parts.push((j, false));
            } else {
                break;
            }
            j += 1;
        }
        // Trailing blank or comment lines belong to what follows.
        while parts.last().map_or(false, |&(p, e)| !e && blank_or_comment(lines[p])) {
            parts.pop();
        }
        if parts.is_empty() {
            i += 1;
            continue;
        }
        // Each branch's body moves as one: its first line to one unit past
        // the `if`/`else` column, the rest keeping their relative nesting.
        let mut shift: isize = 0;
        let mut fresh = true;
        for &(p, is_else) in &parts {
            // A line inside a string or a DSL body is that token's text: it
            // stays exactly as it is.
            if frozen.contains(&p) {
                continue;
            }
            if is_else {
                let l = lines[p].trim_start();
                out[p] = format!("{}{}", " ".repeat(new_if), l);
                fresh = true;
                continue;
            }
            if blank_or_comment(lines[p]) && lines[p].trim().is_empty() {
                continue;
            }
            let ind = indent(lines[p]) as isize;
            if fresh {
                shift = (new_if + UNIT) as isize - ind;
                fresh = false;
            }
            let to = (ind + shift).max(0) as usize;
            out[p] = format!("{}{}", " ".repeat(to), lines[p].trim_start());
        }
        // The header: up to the `if`, then the `if` on its own line.
        if split {
            let cut = lt[k].span.lo as usize - line_lo[i];
            let head = lines[i][..cut].trim_end().to_string();
            let rest = lines[i][cut..].to_string();
            out[i] = format!("{head}\n{}{rest}", " ".repeat(new_if));
        }
        i = parts.last().map_or(i + 1, |&(p, _)| p + 1);
    }
    out.join("\n")
}
