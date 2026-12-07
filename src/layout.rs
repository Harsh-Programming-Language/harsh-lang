// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Layout pass.
//!
//! Turns the flat token stream into a tree of blocks. This is the only part of
//! hrs that understands anything structural, and it understands exactly one
//! thing: which lines are nested inside which.
//!
//! Two rules do all the work:
//!
//!   * A line whose last significant token is `:` or `=>` opens a block. The
//!     following, more-indented lines are its body.
//!   * A more-indented line in any *other* position is a continuation of the
//!     current logical line, not a new block. This is what makes multi-line
//!     method chains work without a leading-dot rule.

use crate::lex::{Span, Tk, Token};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// fn bodies, `do:`, if/else/while/for/loop/unsafe — separated by `;`
    Stmts,
    /// struct/enum/union bodies — separated by `,`
    Fields,
    /// match arms — separated by `,`
    Arms,
    /// impl/trait/mod bodies — no separator
    Items,
    /// A macro invocation's `do:` body (rule 2): statements take `;`, lines
    /// with a top-level `=>` are arms and take `,`
    Macro,
    /// A `macro_rules!` body: one arm per line, each ending in `;`
    MacroRules,
    /// The statements of a repetition `$( .. )*` in a transcriber: every one
    /// takes `;`, the last included
    Rep,
    /// A struct literal, `Point:` in expression position: `field = expr`
    /// lines (emitted `field: expr,`), a bare `field` (shorthand), `..base`
    Lit,
}

#[derive(Debug, Clone)]
pub enum Node {
    Line(Line),
    Block(Block),
    /// A delimited Harsh fragment inside a macro body: a repetition
    /// `$( .. )*` that is the whole of its line (`repetition` is the only
    /// builder). The body is laid out on its own, with the line holding the
    /// opener as its baseline.
    Group(Group),
}

#[derive(Debug, Clone)]
pub struct Group {
    /// `$` `(`.
    pub open: Vec<Token>,
    pub body: Vec<Node>,
    /// `)` and the repetition operator.
    pub close: Vec<Token>,
    /// `Rep` inside statements or a macro body; otherwise the kind of the
    /// enclosing block (arms, fields).
    pub kind: BlockKind,
    /// The body starts on the line after the opener (and so is written as
    /// indented lines) rather than on the opener's line.
    pub body_own_line: bool,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub toks: Vec<Token>,
    pub comments: Vec<Token>,
    pub blank_before: usize,
    pub indent: usize,
    /// This line is the rest of the statement whose block just closed: it
    /// begins with the `)` that closed a paren opened before the block's `:`.
    pub tail_of_block: bool,
}

#[derive(Debug, Clone)]
pub struct Block {
    /// Header line with the trailing `:` (or including `=>`) still attached.
    pub header: Line,
    /// True when the opener was `=>` rather than `:`.
    pub arrow_opener: bool,
    pub kind: BlockKind,
    pub body: Vec<Node>,
    /// The rest of the statement after a block opened inside a paren: begins
    /// with the `)` that closed the group. Nodes, because the tail may open
    /// another such block -- `(|p|: a) <- filter (|q|: b)`.
    pub tail: Vec<Node>,
}

#[derive(Debug)]
pub struct LayoutError {
    pub msg: String,
    pub span: Span,
}

struct PLine {
    indent: usize,
    toks: Vec<Token>,
    blank_before: usize,
}

/// Split the token stream into physical lines, tracking bracket depth so that
/// bracketed regions can suppress layout entirely.
fn physical_lines(toks: Vec<Token>) -> Vec<(PLine, usize)> {
    physical_lines_from(toks, 0)
}

/// As `physical_lines`, counting blank lines from `base_line`: a fragment
/// taken from the middle of a file starts with no blank lines before it.
fn physical_lines_from(toks: Vec<Token>, base_line: usize) -> Vec<(PLine, usize)> {
    let mut out: Vec<(PLine, usize)> = Vec::new();
    let mut cur: Option<PLine> = None;
    let mut depth_at_line_start = 0usize;
    let mut depth = 0usize;
    let mut last_line_no = base_line;

    for t in toks {
        if let Some(indent) = t.line_start {
            if let Some(p) = cur.take() {
                out.push((p, depth_at_line_start));
            }
            let blank = t.line.saturating_sub(last_line_no).saturating_sub(1);
            depth_at_line_start = depth;
            cur = Some(PLine { indent, toks: Vec::new(), blank_before: blank });
        }
        last_line_no = t.line;
        match t.kind {
            Tk::Open(_) => depth += 1,
            Tk::Close(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        if let Some(p) = cur.as_mut() {
            p.toks.push(t);
        }
    }
    if let Some(p) = cur.take() {
        out.push((p, depth_at_line_start));
    }
    out
}

fn last_significant(toks: &[Token]) -> Option<&Token> {
    toks.iter().rev().find(|t| !t.is_comment())
}

fn opens_block(toks: &[Token]) -> Option<bool> {
    match last_significant(toks)?.kind {
        Tk::Colon => Some(false),
        Tk::FatArrow => Some(true),
        // `Point\` line-final: a literal's field list beneath.
        Tk::Backslash => Some(false),
        _ => {
            // `struct Point`, `enum Truth`, `union U`: the header takes one
            // name (and its generics, and a `[where ..]`), so what follows
            // deeper can only be the body. No mark needed.
            if decl_header(toks) {
                Some(false)
            } else {
                None
            }
        }
    }
}

/// A `struct` / `enum` / `union` header line -- after `pub`, `pub(crate)`
/// and the other modifiers -- that does not end in `;` or a mark of its own.
fn decl_header(toks: &[Token]) -> bool {
    let mut sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
    // Attributes written on the header's own line come before it:
    // `#[derive Debug] struct P` is a declaration header as `struct P` is
    // (found 2026-09-24: its fields came out as `x { i32, }`).
    while sig.len() >= 2 && sig[0].kind == Tk::Hash && sig[1].kind == Tk::Open('[') {
        let mut d = 0i32;
        let mut end = None;
        for (k, t) in sig.iter().enumerate().skip(1) {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if d == 0 {
                        end = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(e) = end else { break };
        sig.drain(..=e);
    }
    let mut i = 0;
    // `extern "C"` is a header in its own right, but `extern` is also a
    // modifier (`extern crate`, `pub extern fn`), so it is recognised before
    // the modifier skip eats it.
    // `macro_rules~ name` opens its arms with no mark: nothing but a name can
    // follow, so the header ends itself, as `struct Point` and `impl Foo` do
    // (2026-09-17). Rust's `macro_rules!` is a zone and never reaches here.
    if sig.first().map_or(false, |t| t.is_kw("macro_rules")) {
        return !matches!(
            sig.last().map(|t| &t.kind),
            Some(Tk::Semi) | Some(Tk::Colon) | Some(Tk::Backslash)
        );
    }
    let foreign_block = sig
        .first()
        .map_or(false, |t| t.is_kw("extern") || t.text == "extern")
        && sig.get(1).map_or(true, |t| t.kind == Tk::Str);
    if foreign_block {
        return !matches!(
            sig.last().map(|t| &t.kind),
            Some(Tk::Semi) | Some(Tk::Colon) | Some(Tk::Backslash)
        );
    }
    while i < sig.len() && sig[i].kind == Tk::Ident && crate::rules::MODIFIERS.contains(&sig[i].text.as_str()) {
        i += 1;
        if i < sig.len() && sig[i].kind == Tk::Open('(') {
            while i < sig.len() && sig[i].kind != Tk::Close(')') {
                i += 1;
            }
            i += 1;
        }
    }
    i < sig.len()
        && sig[i].kind == Tk::Ident
        && matches!(
            sig[i].text.as_str(),
            // A declaration's header takes one name (and its generics, and a
            // `[where …]`), so what follows deeper can only be the body: no
            // mark is needed, and none is written. `impl`, `trait`, `mod` and
            // `extern` joined `struct`/`enum`/`union` here on 2026-09-17 --
            // their bodies are items, and a mark that never varies carries no
            // information (`docs/dev/MACRO-DESIGN.md`, the block kit).
            "struct" | "enum" | "union" | "impl" | "trait" | "mod" | "extern"
        )
        && !matches!(sig.last().map(|t| &t.kind), Some(Tk::Semi) | Some(Tk::Colon) | Some(Tk::Backslash))
}

/// A record variant's header inside an enum body: a bare name on its line.
fn variant_header(toks: &[Token]) -> bool {
    let sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
    sig.len() == 1 && sig[0].kind == Tk::Ident && !crate::rules::is_keyword(&sig[0].text)
}

/// Merge continuation lines into logical lines.
///
/// Two things carry a statement across a physical line break: an unclosed
/// bracket, and a deeper-indented next line. Parens are transparent to layout,
/// so a line that ends in `:` while a paren is open still opens a block. The
/// body lines that follow are governed by the same rules with the paren's
/// depth as their baseline, and the line holding the matching `)` splits into
/// the body's last line and a *tail* that rejoins the header's statement.
fn logical_lines(pls: Vec<(PLine, usize)>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut cur: Option<Line> = None;
    let mut pending_comments: Vec<Token> = Vec::new();
    let mut pending_blank = 0usize;
    // Baseline bracket depth of each open paren-block, innermost last. A line
    // whose depth is above the baseline is inside the block's parens; the
    // token that takes it below closes the block.
    let mut baseline: Vec<usize> = Vec::new();
    let mut paren_headers: Vec<usize> = Vec::new();
    // Enum bodies whose variants may open a field list by a bare name:
    // (header indent, body indent once known).
    let mut enum_bodies: Vec<(usize, Option<usize>)> = Vec::new();
    // Absolute bracket depth at the start of the current logical line, so
    // a paren block opened inside another is measured from where it stands.
    let mut cur_depth_in = 0usize;

    let ends_open = |toks: &[Token]| -> bool {
        let sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
        matches!(sig.last().map(|t| &t.kind), Some(Tk::Colon) | Some(Tk::Backslash))
    };

    for (pl, depth_in) in pls {
        if !pl.toks.is_empty() && pl.toks.iter().all(|t| t.is_comment()) {
            if cur.is_none() {
                pending_blank += pl.blank_before;
                pending_comments.extend(pl.toks);
                continue;
            }
        }
        if pl.toks.is_empty() {
            continue;
        }
        let base = *baseline.last().unwrap_or(&0);

        // Does this line take the depth below the innermost baseline? If so
        // the token that does it is the `)` closing the paren-block.
        let mut split_at: Option<usize> = None;
        if base > 0 {
            let mut d = depth_in;
            for (i, t) in pl.toks.iter().enumerate() {
                match t.kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => {
                        d = d.saturating_sub(1);
                        if d < base {
                            split_at = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut toks = pl.toks;
        let mut tail: Option<Vec<Token>> = None;
        let mut closed_header: Option<usize> = None;
        if let Some(k) = split_at {
            tail = Some(toks.split_off(k));
            baseline.pop();
            closed_header = paren_headers.pop();
        }

        // The body part, if any, follows the ordinary rules relative to the
        // baseline it sits above.
        if !toks.is_empty() {
            // Enum bodies: note them and where their variants stand.
            while let Some(&(h, _)) = enum_bodies.last() {
                if pl.indent <= h {
                    enum_bodies.pop();
                } else {
                    break;
                }
            }
            if let Some(last) = enum_bodies.last_mut() {
                if last.1.is_none() && pl.indent > last.0 {
                    last.1 = Some(pl.indent);
                }
            }
            let continues = if depth_in > base {
                true
            } else if let Some(c) = cur.as_ref() {
                // A tail takes deeper lines as its continuation (the chain
                // after a `)`) -- unless the tail itself opens a block, `):`,
                // whose body those lines are. A declaration's header, or a
                // record variant's bare name in an enum body, opens its
                // body by grammar: not a continuation either.
                let variant = variant_header(&c.toks) && enum_bodies.last().map_or(false, |&(_, b)| b == Some(c.indent));
                pl.indent > c.indent && opens_block(&c.toks).is_none() && !variant
            } else {
                false
            };
            if !continues && toks.iter().any(|t| !t.is_comment()) && decl_header(&toks) && toks.iter().any(|t| t.is_kw("enum")) {
                enum_bodies.push((pl.indent, None));
            }
            // (A line deeper than the baseline right after a paren-block
            // header was pushed has nothing to continue: it starts a line.)
            if continues && cur.is_some() {
                cur.as_mut().unwrap().toks.extend(toks);
            } else {
                if let Some(c) = cur.take() {
                    out.push(c);
                }
                cur_depth_in = depth_in;
                cur = Some(Line {
                    indent: pl.indent,
                    toks,
                    comments: std::mem::take(&mut pending_comments),
                    blank_before: pl.blank_before + std::mem::take(&mut pending_blank),
                    tail_of_block: false,
                });
            }
            // Did this line open a block inside a paren? Then it is complete
            // as a header, and what follows is the block body.
            let c = cur.as_ref().unwrap();
            let depth_after = {
                let mut d = cur_depth_in;
                for t in &c.toks {
                    match t.kind {
                        Tk::Open(_) => d += 1,
                        Tk::Close(_) => d = d.saturating_sub(1),
                        _ => {}
                    }
                }
                d
            };
            let innermost_is_paren = {
                let mut stack: Vec<char> = Vec::new();
                for t in &c.toks {
                    match t.kind {
                        Tk::Open(ch) => stack.push(ch),
                        Tk::Close(_) => {
                            stack.pop();
                        }
                        _ => {}
                    }
                }
                stack.last() == Some(&'(')
            };
            if ends_open(&c.toks) && depth_after > base && innermost_is_paren {
                baseline.push(depth_after);
                paren_headers.push(out.len());
                out.push(cur.take().unwrap());
            }
        }

        // The tail rejoins the statement whose block just closed. A `)` in
        // it that closes the next block out -- `value += 1))`, two blocks
        // closing on one line -- splits it again: each part rejoins its own
        // header, innermost first (a logic error until 2026-11-30: the outer
        // `)` was kept inside the inner statement, and the braces came out
        // in the wrong order).
        let mut pending_tail = tail.map(|t| (t, closed_header));
        while let Some((mut t, closed_header)) = pending_tail.take() {
            {
                let outer = *baseline.last().unwrap_or(&0);
                if outer > 0 {
                    let mut d = base;
                    let mut at = None;
                    for (i, x) in t.iter().enumerate() {
                        match x.kind {
                            Tk::Open(_) => d += 1,
                            Tk::Close(_) => {
                                d = d.saturating_sub(1);
                                if d < outer && i > 0 {
                                    at = Some(i);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(i) = at {
                        let rest = t.split_off(i);
                        baseline.pop();
                        let hdr = paren_headers.pop();
                        pending_tail = Some((rest, hdr));
                    }
                }
            }
            if let Some(c) = cur.take() {
                out.push(c);
            }
            // Its indent is the header's -- the line that opened the paren
            // block this `)` closed, not whatever nested block opened last
            // inside it -- so that deeper lines continue it.
            let header_indent = closed_header
                .and_then(|i| out.get(i))
                .map(|l| l.indent)
                .or_else(|| {
                    out.iter().rev().find(|l| opens_block(&l.toks).is_some()).map(|l| l.indent)
                })
                .unwrap_or(pl.indent);
            cur_depth_in = base;
            cur = Some(Line {
                indent: header_indent,
                toks: t,
                comments: Vec::new(),
                blank_before: 0,
                tail_of_block: true,
            });
            // The tail may itself open a paren block -- `) <- map (|line|
            // view! do:` -- and then it is a header too.
            let c = cur.as_ref().unwrap();
            let base = *baseline.last().unwrap_or(&0);
            let mut d = cur_depth_in;
            let mut stack: Vec<char> = Vec::new();
            for t in &c.toks {
                match t.kind {
                    Tk::Open(ch) => {
                        d += 1;
                        stack.push(ch);
                    }
                    Tk::Close(_) => {
                        d = d.saturating_sub(1);
                        stack.pop();
                    }
                    _ => {}
                }
            }
            if ends_open(&c.toks) && d > base && stack.last() == Some(&'(') {
                baseline.push(d);
                paren_headers.push(out.len());
                out.push(cur.take().unwrap());
            }
        }
    }
    if let Some(c) = cur.take() {
        out.push(c);
    }
    if !pending_comments.is_empty() {
        out.push(Line {
            indent: 0,
            toks: pending_comments,
            comments: Vec::new(),
            blank_before: pending_blank,
            tail_of_block: false,
        });
    }
    out
}

/// Classify a block from its header line.
///
/// Splitting at a top-level `=` first is what keeps `-> impl IntoResponse:`
/// from being misread as an impl block, while still letting
/// `let x = match y:` be recognised as a match.
fn classify(header: &[Token], outer: BlockKind) -> BlockKind {
    let sig: Vec<&Token> = header.iter().filter(|t| !t.is_comment()).collect();


    // `macro_rules! name:` holds arms; `name! do:` is a macro body written in
    // Harsh (HSX when its first line begins with `<`, decided by the caller).
    if sig.first().map_or(false, |t| t.is_kw("macro_rules")) {
        return BlockKind::MacroRules;
    }
    if macro_do_header(header) {
        return BlockKind::Macro;
    }
    // The transcriber of a `macro_rules!` arm is a macro body too.
    if outer == BlockKind::MacroRules {
        return BlockKind::Macro;
    }


    // A header ending in `\`: a declaration's field list (`struct Point\`,
    // or a record variant inside an enum), else a literal's. A declaration
    // header without a mark is a field list too.
    if sig.last().map_or(false, |t| t.kind == Tk::Backslash) {
        // `match v\` opens the arms: a specification block in use, like a
        // literal's fields, separated by `,` (2026-09-18: `match v:` and
        // `match v do:` are dropped; `\` is the spelling in both forms).
        let is_match = {
            let mut d = 0i32;
            sig.iter().any(|t| {
                match t.kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => d -= 1,
                    _ => {}
                }
                d == 0 && t.is_kw("match")
            })
        };
        if is_match {
            return BlockKind::Arms;
        }
        let is_decl = sig.iter().any(|t| t.kind == Tk::Ident && matches!(t.text.as_str(), "struct" | "enum" | "union"));
        return if is_decl || outer == BlockKind::Fields { BlockKind::Fields } else { BlockKind::Lit };
    }
    if decl_header(header) {
        // `struct`/`enum`/`union` bodies are fields, separated by `,`;
        // `impl`/`trait`/`mod`/`extern` bodies are items, separated by nothing.
        let item_body = sig.iter().any(|t| {
            t.kind == Tk::Ident && matches!(t.text.as_str(), "impl" | "trait" | "mod" | "extern")
        });
        return if item_body { BlockKind::Items } else { BlockKind::Fields };
    }
    let mut depth = 0i32;
    let mut eq_at = None;
    for (i, t) in sig.iter().enumerate() {
        match t.kind {
            Tk::Open(_) => depth += 1,
            Tk::Close(_) => depth -= 1,
            Tk::Eq if depth == 0 => {
                eq_at = Some(i);
                break;
            }
            _ => {}
        }
    }
    let scan: &[&Token] = match eq_at {
        Some(i) => &sig[(i + 1)..],
        None => &sig[..],
    };

    // A `fn` anywhere makes a fn body (`-> impl IntoResponse:` is not an
    // impl). Otherwise the keyword nearest the colon, at the depth the
    // header ends at, governs: `x if guard && match p <- kind:` opens the
    // match's arms, not the guard's block.
    if scan.iter().any(|t| t.is_kw("fn")) {
        return BlockKind::Stmts;
    }
    let end_depth: i32 = {
        let mut d = 0i32;
        for t in scan {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                _ => {}
            }
        }
        d.max(0)
    };
    let mut d = 0i32;
    let mut found: Option<BlockKind> = None;
    for t in scan {
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Ident if d == end_depth => {
                let k = match t.text.as_str() {
                    "struct" | "enum" | "union" => Some(BlockKind::Fields),
                    "impl" | "trait" | "mod" | "extern" => Some(BlockKind::Items),
                    "match" => Some(BlockKind::Arms),
                    "if" | "else" | "while" | "for" | "loop" | "unsafe" | "do" => Some(BlockKind::Stmts),
                    _ => None,
                };
                if k.is_some() {
                    found = k;
                }
            }
            _ => {}
        }
    }
    if let Some(k) = found {
        return k;
    }
    // `Gpoint:` inside an enum body is a record variant, not a statement block.
    if outer == BlockKind::Fields {
        return BlockKind::Fields;
    }
    BlockKind::Stmts
}

/// A `\` opens a *specification block* -- Rust's `{ a, b }` groupings: a
/// declaration's fields, a literal's or a pattern's, a match's arms, a `!`
/// macro's brace call -- and such a block always belongs to the construct
/// written before it: `Point\ x = 1`, `match v\`, `struct P\ a: T`, `hm!\`.
/// Alone it means nothing (the user's ruling, 2026-09-20): `let x = \ 4 * 2`
/// used to emit `{ 4 * 2, }` without a word. It has nothing to do with calls,
/// and it is not `do:`, which opens a block of *statements*.
fn check_backslash_head(sig: &[&Token]) -> Result<(), LayoutError> {
    // A declaration owns its `\` whatever its header ends in -- a name, the
    // `>` of its generics, or the `]` of a bracketed where clause:
    // `struct Wrapper<T> [where T: Display]\ field: T`.
    let mut k = 0;
    while k < sig.len() && sig[k].kind == Tk::Ident && crate::rules::MODIFIERS.contains(&sig[k].text.as_str()) && !sig[k].is_kw("const") {
        k += 1;
        if k < sig.len() && sig[k].kind == Tk::Open('(') {
            while k < sig.len() && sig[k].kind != Tk::Close(')') {
                k += 1;
            }
            k += 1;
        }
    }
    let declaration = k + 1 < sig.len()
        && sig[k].kind == Tk::Ident
        && matches!(sig[k].text.as_str(), "struct" | "enum" | "union")
        && sig[k + 1].kind == Tk::Ident;
    if declaration {
        return Ok(());
    }
    for i in (0..sig.len()).filter(|&i| sig[i].kind == Tk::Backslash) {
        // A match's arms: whatever the scrutinee ends in.
        let mut d = 0i32;
        let mut open_match: Option<i32> = None;
        for t in &sig[..i] {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if open_match.map_or(false, |m| d < m) {
                        open_match = None;
                    }
                }
                Tk::FatArrow | Tk::Backslash if open_match == Some(d) => open_match = None,
                Tk::Ident if t.is_kw("match") => open_match = Some(d),
                _ => {}
            }
        }
        if open_match == Some(d) {
            continue;
        }
        let headed = match i.checked_sub(1).map(|p| sig[p]) {
            // A name or the end of a path: a type, a variant, a declaration.
            Some(p) if p.kind == Tk::Ident => p.text == "Self" || !crate::rules::is_keyword(&p.text),
            // `Wrapper<T>\`: generics close the head.
            Some(p) if p.kind == Tk::Gt => true,
            // `hm!\`: a `!` macro's brace call.
            Some(p) if p.text == "!" => i >= 2 && sig[i - 2].kind == Tk::Ident && sig[i - 2].span.hi == p.span.lo,
            _ => false,
        };
        if !headed {
            return Err(LayoutError {
                msg: "`\\` opens a specification block and follows the construct it specifies: `Point\\ x = 1`, `match v\\ p => e`, `struct P\\ a: T`; alone it means nothing (a block of statements is `do:`)".into(),
                span: sig[i].span,
            });
        }
        // A `!` macro's brace call is the macro's own syntax.
        if i >= 1 && sig[i - 1].text == "!" {
            continue;
        }
        // A literal as an argument is isolated, as any argument of several
        // tokens: `push (Card\ id = 1)`, `Ok (View\ title = t)` (ShopBill's
        // S2, refused since 0.8.2; it became `push(Card) { .. }`, rustc's
        // error pointing at the generated brace). A constructor's single
        // argument needs no parentheses only when it is one atom with a
        // prefix (`Some &x`); a literal is not one (the user, 2026-10-12).
        // Its head -- a path, perhaps with generics -- is an argument when
        // what precedes it ends an atom: a name that is not a keyword, a
        // literal, a `)`, a `$`, a macro's `!`. Not inside a `~` call's
        // stream, which is its macro's.
        {
            let mut h = i - 1;
            if sig[h].kind == Tk::Gt {
                let mut d = 0i32;
                while h > 0 {
                    match sig[h].kind {
                        Tk::Gt => d += 1,
                        Tk::Lt => {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    h -= 1;
                }
                h = h.saturating_sub(1);
                // `P.<i32>\`: the generic call's `.` belongs to the head.
                if h > 0 && matches!(sig[h].kind, Tk::Dot | Tk::PathSep) {
                    h -= 1;
                }
            }
            while h >= 2 && matches!(sig[h - 1].kind, Tk::Dot | Tk::PathSep) && sig[h - 2].kind == Tk::Ident {
                h -= 2;
            }
            let in_stream = sig[..h].iter().any(|t| t.tilde);
            let prev = if h > 0 { Some(sig[h - 1]) } else { None };
            let is_arg = !in_stream
                && prev.map_or(false, |p| match p.kind {
                    Tk::Ident => !crate::rules::is_keyword(&p.text),
                    Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::TupleIdx | Tk::Close(_) => true,
                    Tk::Punct => p.text == "$" || (p.text == "!" && !p.tilde),
                    _ => false,
                });
            if is_arg {
                let callee = prev.map(|p| if p.kind == Tk::Ident || p.text == "!" { p.text.clone() } else { String::new() }).unwrap_or_default();
                let head: String = sig[h..i].iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join("").replace("::", ".");
                let call = if callee.is_empty() { "f".to_string() } else if callee == "!" { format!("{}!", sig[h.saturating_sub(2)].text) } else { callee };
                return Err(LayoutError {
                    msg: format!(
                        "a literal as an argument is isolated, as any argument of several tokens: `{call} ({head}\\ …)`, with its fields on the same line or beneath it and the `)` after them"
                    ),
                    span: sig[h].span,
                });
            }
        }
        // A literal as an item of an array or a tuple is isolated (the
        // user's ruling, 2026-11-30, refused from 0.11.0): the bracket's
        // commas and the literal's are two kinds, `[ E.A, E.P\ x = 1, y = 2 ]`
        // is one item or two. After `(` the parens are its isolation.
        {
            let mut h = i - 1;
            while h >= 2 && matches!(sig[h - 1].kind, Tk::Dot | Tk::PathSep) && sig[h - 2].kind == Tk::Ident {
                h -= 2;
            }
            let after = if h > 0 { Some(sig[h - 1]) } else { None };
            // The group the literal stands in, and whether it is a macro's.
            let mut d = 0i32;
            let mut g = None;
            for k in (0..h).rev() {
                match sig[k].kind {
                    Tk::Close(_) => d += 1,
                    Tk::Open(_) => {
                        if d == 0 {
                            g = Some(k);
                            break;
                        }
                        d -= 1;
                    }
                    _ => {}
                }
            }
            let collection = g.map_or(false, |g| matches!(sig[g].kind, Tk::Open('[') | Tk::Open('(')) && !(g > 0 && sig[g - 1].text == "!"));
            let item = after.map_or(false, |p| p.kind == Tk::Comma || p.kind == Tk::Open('['));
            let in_stream = sig[..h].iter().any(|t| t.tilde);
            if collection && item && !in_stream && sig[h].kind == Tk::Ident {
                let head: String = sig[h..i].iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join("").replace("::", ".");
                return Err(LayoutError {
                    msg: format!(
                        "a literal inside an array or a tuple is isolated: `({head}\\ …)` -- the bracket's commas and the literal's are two kinds, and only the parens tell them apart; which items you meant is yours to write"
                    ),
                    span: sig[h].span,
                });
            }
        }
        // The list this `\` opens on its line: to the end of the line, or
        // to the `)` closing a group opened before it; a pattern after `let`
        // (`let P\ x, y = ..`) ends at the binding's `=`.
        let pattern = (0..i).rev().find(|&k| sig[k].is_kw("let")).map_or(false, |l| !sig[l..i].iter().any(|t| t.kind == Tk::Eq));
        // An arm's pattern, before its `=>`: its list ends at the `|` of an
        // or-pattern or at the `=>` (`A\ x, .. | B\ x, .. => e` is two
        // patterns side by side, not a literal inside a literal).
        let arm_pattern = {
            let mut d = 0i32;
            let mut found = false;
            for t in &sig[(i + 1)..] {
                match t.kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => d -= 1,
                    Tk::FatArrow if d == 0 => {
                        found = true;
                        break;
                    }
                    _ => {}
                }
                if d < 0 {
                    break;
                }
            }
            found
        };
        // Inside brackets written across lines (`[`, one element per line),
        // the list ends with its physical line, and a comma there is the
        // group's separator, not the list's.
        let in_group = sig[..i].iter().fold(0i32, |d, t| match t.kind {
            Tk::Open(_) => d + 1,
            Tk::Close(_) => d - 1,
            _ => d,
        }) > 0;
        let mut d = 0i32;
        let mut end = sig.len();
        let mut by_line = false;
        for (k, t) in sig.iter().enumerate().skip(i + 1) {
            if in_group && t.line_start.is_some() {
                end = k;
                by_line = true;
                break;
            }
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if d < 0 {
                        end = k;
                        break;
                    }
                }
                Tk::Eq if d == 0 && pattern => {
                    end = k;
                    break;
                }
                Tk::FatArrow if d == 0 && arm_pattern => {
                    end = k;
                    break;
                }
                Tk::Punct if d == 0 && (arm_pattern || pattern) && t.text == "|" => {
                    end = k;
                    break;
                }
                _ => {}
            }
        }
        if end <= i + 1 {
            continue;
        }
        // A trailing comma: a list ends with its last entry (the user's
        // rule; `inner = Animal\ name = x,` on a field line was accepted).
        if sig[end - 1].kind == Tk::Comma && !by_line {
            return Err(LayoutError {
                msg: "`,` is not written at the end of a field list; a comma separates entries on one line, the newline separates field lines".into(),
                span: sig[end - 1].span,
            });
        }
        // A literal inside a literal on one line (the user's rule,
        // 2026-09-29): where the inner one ends cannot be seen, so it is
        // parenthesised. Its fields on their own lines need no parentheses:
        // the line ends it.
        let mut d = 0i32;
        for t in &sig[(i + 1)..end] {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Backslash if d == 0 => {
                    return Err(LayoutError {
                        msg: "a literal inside a literal on one line: parenthesise the inner one, so the reader sees where it ends -- `a = (Inner\\ x = 1), b = 2` when `b` is the outer literal's, `a = (Inner\\ x = 1, b = 2)` when it is the inner's -- or give the outer literal one field per line".into(),
                        span: t.span,
                    });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The same retired spellings written on one line: `match x: a => 1, b => 2`,
/// `match x do: …`, `struct P: a: T`, `enum E: A, B`, `union U: a: T`.
///
/// Each migration refused the header that *ends* in `:` and left the inline
/// form standing, so two spellings emitted the same Rust (found 2026-09-20 by
/// reading the Book, which taught one of them in a snippet that compiled).
/// A specification block is opened by `\\` in both forms; the mid-line `:`
/// is refused here with the message its line-final twin gets.
fn check_inline_old_marks(sig: &[&Token]) -> Result<(), LayoutError> {
    // `m!\` -- a Rust macro's brace call with a Harsh body -- retired
    // 2026-09-22 (A2): a stream that is not a list of expressions is written
    // in braces, `m! { … }`. After a `~` call's mark a `\` is only a token of
    // the macro's stream, and stays.
    // `m! do:` and `#:` retired 2026-09-23, with the DSL modes they opened
    // (HSX markup, the brace tree): a Rust macro's stream is Rust, in braces,
    // with Harsh only in its holes (the user's principle 2). `do:` after a
    // macro was the macro's body; a block passed as an argument is isolated
    // like any other argument (his case 1).
    for w in sig.windows(4) {
        let bang = w[1].kind == Tk::Punct && w[1].text == "!" && !w[1].tilde && w[0].kind == Tk::Ident && w[0].span.hi == w[1].span.lo;
        if bang && w[2].is_kw("do") && w[3].kind == Tk::Colon {
            let name = &w[0].text;
            return Err(LayoutError {
                msg: format!(
                    "`{name}! do:` is retired: the macro's own stream is written in braces, as Rust expects it, `{name}! {{ … }}`, with Harsh in holes `@: … :@`; a block passed as an argument is isolated, `{name}! (do: …)`"
                ),
                span: w[2].span,
            });
        }
    }
    for w in sig.windows(2) {
        if w[0].kind == Tk::Punct && w[0].text == "#" && w[1].kind == Tk::Colon && w[0].span.hi == w[1].span.lo {
            return Err(LayoutError {
                msg: "`#:` is retired: a grouping whose grammar is its author's is a macro's, written in its braces, `m! { … }`".into(),
                span: w[0].span,
            });
        }
    }
    for w in sig.windows(3) {
        let bang = w[1].kind == Tk::Punct && w[1].text == "!" && !w[1].tilde && w[0].kind == Tk::Ident && w[0].span.hi == w[1].span.lo;
        if bang && w[2].kind == Tk::Backslash && w[1].span.hi == w[2].span.lo {
            let name = &w[0].text;
            return Err(LayoutError {
                msg: format!(
                    "`{name}!\\` is retired: a macro's stream is written as Rust expects it, in braces, `{name}! {{ … }}`; a list of values is applied, `{name}! a b`"
                ),
                span: w[2].span,
            });
        }
    }
    // `@: … :@` marks a hole of Harsh inside a macro's `{ … }` body (ruling
    // 16, B1, 2026-09-22). A body is a verbatim zone the layout never sees,
    // so a mark that reaches here is outside one, and is refused. `n @ 1..=5`
    // is a pattern binding: its `@` is never tight against a `:`.
    // Refused only where no `name! { … }` encloses the mark: in source every
    // such body is set aside before the layout runs, so a mark inside one
    // comes from a `~` transcriber, whose author writes the holes its
    // expansion needs (2026-09-23).
    let mut enclosing: Vec<bool> = Vec::new();
    for (i, w) in sig.windows(2).enumerate() {
        match w[0].kind {
            Tk::Open(c) => enclosing.push(c == '{' && i > 0 && sig[i - 1].text == "!"),
            Tk::Close(_) => {
                enclosing.pop();
            }
            _ => {}
        }
        if enclosing.iter().any(|&b| b) {
            continue;
        }
        let open = w[0].kind == Tk::Punct && w[0].text == "@" && w[1].kind == Tk::Colon;
        let close = w[0].kind == Tk::Colon && w[1].kind == Tk::Punct && w[1].text == "@";
        if (open || close) && w[0].span.hi == w[1].span.lo {
            let mark = if open { "@:" } else { ":@" };
            return Err(LayoutError {
                msg: format!("`{mark}` marks a hole of Harsh inside a macro's `{{ … }}` body; outside one it means nothing"),
                span: w[0].span,
            });
        }
    }
    let last = sig.len().saturating_sub(1);
    // A declaration: modifiers, then `struct` / `enum` / `union`.
    let mut k = 0;
    while k < sig.len() && sig[k].kind == Tk::Ident && crate::rules::MODIFIERS.contains(&sig[k].text.as_str()) && !sig[k].is_kw("const") {
        k += 1;
        if k < sig.len() && sig[k].kind == Tk::Open('(') {
            while k < sig.len() && sig[k].kind != Tk::Close(')') {
                k += 1;
            }
            k += 1;
        }
    }
    if k < sig.len() && sig[k].kind == Tk::Ident && matches!(sig[k].text.as_str(), "struct" | "enum" | "union") {
        let name = sig.get(k + 1).map(|t| t.text.clone()).unwrap_or_default();
        // Up to the `\\`: a `:` inside generics (`<T: Clone>`) or a bracketed
        // `[where …]` is a bound's, and after the `\\` it is a field's.
        let (mut d, mut a) = (0i32, 0i32);
        for (i, t) in sig.iter().enumerate().skip(k + 1) {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Lt => a += 1,
                Tk::Gt if a > 0 => a -= 1,
                Tk::Punct if t.text == ">>" && a > 0 => a = (a - 2).max(0),
                Tk::Backslash if d == 0 => break,
                Tk::Colon if d == 0 && a == 0 && i != last => {
                    return Err(LayoutError {
                        msg: format!(
                            "a declaration's body follows its name with no mark: `{kw} {name}` with the fields beneath, or `{kw} {name}\\ a: T, b: U` inline",
                            kw = sig[k].text
                        ),
                        span: t.span,
                    });
                }
                _ => {}
            }
        }
        return Ok(());
    }
    // A match, at any depth (parens are transparent to layout): the first
    // `:` at the keyword's own depth, before its `\\` or its first `=>`, is
    // the old opener (with or without `do`).
    for m in (0..sig.len()).filter(|&i| sig[i].is_kw("match")) {
        let mut d = 0i32;
        for (i, t) in sig.iter().enumerate().skip(m + 1) {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) if d == 0 => break,
                Tk::Close(_) => d -= 1,
                Tk::Backslash | Tk::FatArrow if d == 0 => break,
                Tk::Colon if d == 0 && i != last => {
                    let end = if i > m + 1 && sig[i - 1].is_kw("do") { i - 1 } else { i };
                    let head: Vec<&str> = sig[m..end].iter().map(|t| t.text.as_str()).collect();
                    return Err(LayoutError {
                        msg: format!(
                            "a match's arms are opened by `\\`: inline `{}\\ p => e, q => f`, or `{}\\` with the arms beneath it",
                            head.join(" "),
                            head.join(" ")
                        ),
                        span: t.span,
                    });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// A closure's parameters are one list, separated by commas, `|a: A, b: B|`:
/// `|a: A| (b: B)|` -- function-style groups after the closing `|` -- was
/// transpiled into broken Rust (H7, found building Docreview, 2026-09-30).
fn check_closure_params(sig: &[&Token]) -> Result<(), LayoutError> {
    let bar = |t: &Token| t.kind == Tk::Punct && t.text == "|";
    let mut open_bar: Option<usize> = None;
    let mut k = 0;
    while k < sig.len() {
        if bar(sig[k]) {
            match open_bar {
                None => open_bar = Some(k),
                Some(_) => {
                    // The closing `|`: is it followed by a group, then `|`?
                    if sig.get(k + 1).map_or(false, |t| t.kind == Tk::Open('(')) {
                        let mut d = 0i32;
                        let mut j = k + 1;
                        while j < sig.len() {
                            match sig[j].kind {
                                Tk::Open(_) => d += 1,
                                Tk::Close(_) => {
                                    d -= 1;
                                    if d == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            j += 1;
                        }
                        if sig.get(j + 1).map_or(false, |t| bar(t)) {
                            return Err(LayoutError {
                                msg: "a closure's parameters are one list, separated by commas: `|a: A, b: B|`".into(),
                                span: sig[k + 1].span,
                            });
                        }
                    }
                    open_bar = None;
                }
            }
        } else if sig[k].text == "||" {
            open_bar = None;
        }
        k += 1;
    }
    Ok(())
}

/// `if c: a else:` with a block beneath: an inline branch, then a block
/// `else`. It used to reach the Rust as written (found applying the
/// handwriting rules, 2026-09-29); now an error naming the two forms that
/// work -- both inline, or both blocks.
fn check_inline_if_block_else(sig: &[&Token]) -> Result<(), LayoutError> {
    let n = sig.len();
    if n < 4 || sig[n - 1].kind != Tk::Colon || !sig[n - 2].is_kw("else") {
        return Ok(());
    }
    let mut depth = 0i32;
    let mut after_if = false;
    for t in &sig[..(n - 2)] {
        match t.kind {
            Tk::Open(_) => depth += 1,
            Tk::Close(_) => depth -= 1,
            _ => {}
        }
        if depth == 0 && t.is_kw("if") {
            after_if = true;
        }
        if depth == 0 && after_if && t.kind == Tk::Colon {
            return Err(LayoutError {
                msg: "an `if` with an inline branch takes an inline `else` -- `if c: a else: b` -- and a block `else` takes a block `if`: `if c:` with its branch beneath, then `else:` with its own".into(),
                span: t.span,
            });
        }
    }
    Ok(())
}

/// `<-` is Rust's `.`, always (the user, 2026-12-02): `x<-y` is the field or
/// method `x.y`, never the comparison, which is written `x < -y` (a
/// one-sided `x< -y` is refused since the rulings of 2026-12-03). It is tight on both sides or spaced on both:
/// `x<- y` and `x <-y` say nothing more and are refused. (2026-10-04 refused
/// every tight form, after `t<-below` compiled as a field access.)
/// And a name follows it, always.
fn check_arrow_spacing(sig: &[&Token]) -> Result<(), LayoutError> {
    for (k, t) in sig.iter().enumerate() {
        if t.kind != Tk::LArrow || t.synthetic {
            continue;
        }
        let tight_left = t.line_start.is_none() && k > 0 && sig[k - 1].span.hi == t.span.lo && sig[k - 1].line == t.line;
        let tight_right = sig.get(k + 1).map_or(false, |n| n.span.lo == t.span.hi && n.line == t.line);
        if tight_left != tight_right && t.line_start.is_none() {
            return Err(LayoutError {
                msg: "`<-` is written tight on both sides, `value<-method`, or spaced on both, `value <- method`; a comparison with a negative is `value < -x`".into(),
                span: t.span,
            });
        }
        // `<-` reaches into a value, so a name follows it -- a field or a
        // method (the user, 2026-10-04). A number, a negative, a bracket
        // never can: `x <- 3` is the tuple item `t.3` or the comparison
        // `x < -3` misspelt, and `t <- 3` compiled silently as `t.3`.
        if let Some(n) = sig.get(k + 1) {
            if n.kind != Tk::Ident {
                return Err(LayoutError {
                    msg: "`<-` reaches a field or a method by its name; a tuple's item is `t.3`, and a comparison with a negative is `x < -3`".into(),
                    span: n.span,
                });
            }
        }
    }
    Ok(())
}

/// A `;` ending a line (the user's rule, 2026-09-30): Harsh writes no
/// semicolons; a block whose last value is to be discarded ends with a line
/// `()`, which says so where the block's value goes. A macro's body and a
/// `macro_rules!` arm are Rust's own syntax and keep theirs; a `;` inside
/// brackets (`[u8; 4]`, a Rust block in braces) is not at a line's end.
fn check_trailing_semi(sig: &[&Token], outer: BlockKind) -> Result<(), LayoutError> {
    let Some(last) = sig.last() else { return Ok(()) };
    if last.kind != Tk::Semi || matches!(outer, BlockKind::Macro | BlockKind::MacroRules) {
        return Ok(());
    }
    let depth: i32 = sig.iter().map(|t| match t.kind {
        Tk::Open(_) => 1,
        Tk::Close(_) => -1,
        _ => 0,
    }).sum();
    if depth != 0 {
        return Ok(());
    }
    Err(LayoutError {
        msg: "Harsh writes no `;`: a block whose last value is to be discarded ends with a line `()` -- `set <- insert x`, and `()` beneath it".into(),
        span: last.span,
    })
}

/// The spellings this language does not have, each named with its
/// replacement: a declaration header ending in `:` (its body follows the
/// name, no mark), a record variant `Name:` (bare `Name`), and a literal
/// opened with `:` (`Point\`).
fn check_old_marks(ln: &Line, outer: BlockKind) -> Result<(), LayoutError> {
    let sig: Vec<&Token> = ln.toks.iter().filter(|t| !t.is_comment()).collect();
    let Some(last) = sig.last() else { return Ok(()) };
    check_trailing_semi(&sig, outer)?;
    check_closure_params(&sig)?;
    check_arrow_spacing(&sig)?;
                    check_inline_if_block_else(&sig)?;
    check_inline_old_marks(&sig)?;
    check_backslash_head(&sig)?;
    // A declaration or item header may end in neither `:` nor `do` (nor
    // `do:`): those constructs take no opener at all. `struct P do` is the
    // old `struct P:` with the other opener, and is refused the same way.
    let ends_in_do = last.is_kw("do")
        || (last.kind == Tk::Colon && sig.len() >= 2 && sig[sig.len() - 2].is_kw("do"));
    if ends_in_do {
        let head: Vec<&Token> = sig.iter().copied().filter(|t| !t.is_kw("do") && t.kind != Tk::Colon).collect();
        let kw = head.iter().find(|t| {
            t.kind == Tk::Ident
                && matches!(t.text.as_str(), "struct" | "enum" | "union" | "impl" | "trait" | "mod" | "extern" | "macro_rules")
        });
        if let Some(kw) = kw {
            let name = head.iter().skip_while(|t| t.text != kw.text).nth(1).map(|t| t.text.clone()).unwrap_or_default();
            let what = if matches!(kw.text.as_str(), "struct" | "enum" | "union") { "the fields" } else { "the items" };
            return Err(LayoutError {
                msg: format!("`{}` takes no opener: write `{} {name}` with {what} beneath it", kw.text, kw.text),
                span: last.span,
            });
        }
    }
    if last.kind != Tk::Colon {
        return Ok(());
    }
    // `match v:` and `match v do:` are dropped (2026-09-18): a match's arms
    // are a specification block in use, opened by `\` like a literal's
    // fields -- `match v\` with the arms beneath, or `match v\ p => e, q => f`.
    {
        let mut d = 0i32;
        let is_match = sig.iter().any(|t| {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                _ => {}
            }
            d == 0 && t.is_kw("match")
        });
        // A `:` inside a bracket still open at the line's end is a closure's,
        // `match x <- and_then (|d|:` with its body beneath (2026-10-03).
        let open_at_end = sig.iter().fold(0i32, |d, t| match t.kind {
            Tk::Open(_) => d + 1,
            Tk::Close(_) => d - 1,
            _ => d,
        }) > 0;
        if is_match && !open_at_end && !sig.iter().any(|t| t.is_kw("if") || t.is_kw("while")) {
            let head_end = sig.len() - if sig.len() >= 2 && sig[sig.len() - 2].is_kw("do") { 2 } else { 1 };
            let head: Vec<&str> = sig[..head_end].iter().map(|t| t.text.as_str()).collect();
            return Err(LayoutError {
                msg: format!("a match's arms are opened by `\\`: `{}\\` with the arms beneath it, or inline `{}\\ p => e, q => f`", head.join(" "), head.join(" ")),
                span: last.span,
            });
        }
    }
    // A header ending in `#:` is the retired pseudo-block mark, not an old
    // `:`: `check_inline_old_marks` (called above) reports it, with the
    // message that fits.
    if sig.len() >= 2 && sig[sig.len() - 2].text == "#" && sig[sig.len() - 2].span.hi == last.span.lo {
        return Ok(());
    }
    let mut k = 0;
    while k < sig.len() && sig[k].kind == Tk::Ident && crate::rules::MODIFIERS.contains(&sig[k].text.as_str()) && !sig[k].is_kw("const") {
        k += 1;
        if k < sig.len() && sig[k].kind == Tk::Open('(') {
            while k < sig.len() && sig[k].kind != Tk::Close(')') {
                k += 1;
            }
            k += 1;
        }
    }
    if k < sig.len() && sig[k].kind == Tk::Ident && matches!(sig[k].text.as_str(), "struct" | "enum" | "union") {
        let name = sig.get(k + 1).map(|t| t.text.clone()).unwrap_or_default();
        return Err(LayoutError {
            msg: format!(
                "a declaration's body follows its name with no mark: `{kw} {name}` with the fields beneath, or `{kw} {name}\\ a: T, b: U` inline",
                kw = sig[k].text
            ),
            span: last.span,
        });
    }
    // `macro_rules~ name:` lost its colon with the item bodies: its arms are a
    // specification block, and the header ends itself.
    if k < sig.len() && sig[k].is_kw("macro_rules") {
        let name = sig.get(k + 2).map(|t| t.text.clone()).unwrap_or_default();
        return Err(LayoutError {
            msg: format!("a macro's arms follow its header with no mark: `macro_rules~ {name}` with the arms beneath it"),
            span: last.span,
        });
    }
    // Item bodies lost their `:` on 2026-09-17: the header ends itself, as a
    // declaration's does, and one spelling per construct.
    if k < sig.len()
        && sig[k].kind == Tk::Ident
        && matches!(sig[k].text.as_str(), "impl" | "trait" | "mod" | "extern")
    {
        let head: String = sig[k..(sig.len() - 1)]
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        return Err(LayoutError {
            msg: format!(
                "an item body follows its header with no mark: `{head}` with the items beneath it"
            ),
            span: last.span,
        });
    }
    if outer == BlockKind::Fields && sig.len() == 2 && sig[0].kind == Tk::Ident {
        return Err(LayoutError {
            msg: format!("a record variant's fields follow its name with no mark: `{}` with the fields beneath, or `({}\\ a: T)` inline", sig[0].text, sig[0].text),
            span: last.span,
        });
    }
    if literal_header(&sig, matches!(outer, BlockKind::Stmts | BlockKind::Macro | BlockKind::Rep | BlockKind::Lit | BlockKind::Arms)) {
        let name = sig[sig.len() - 2].text.clone();
        return Err(LayoutError {
            msg: format!("a struct is built with `{name}\\`: `{name}\\ x = 1, y = 2` inline, or `{name}\\` with one field per line"),
            span: last.span,
        });
    }
    Ok(())
}

fn check_old_inline_literal(ln: &Line, outer: BlockKind) -> Result<(), LayoutError> {
    let value_position = matches!(outer, BlockKind::Stmts | BlockKind::Macro | BlockKind::Rep | BlockKind::Lit | BlockKind::Arms);
    let sig: Vec<&Token> = ln.toks.iter().filter(|t| !t.is_comment()).collect();
    let mut stack: Vec<char> = Vec::new();
    // A closure's parameter list, between its bars: `|m: String, a: u32|`
    // declares parameters, and `a: u32` there is no old literal (found
    // 2026-12-04: `|m: String, a: u32| E\ msg = m` was refused, naming `a`).
    let mut bars_at: Option<usize> = None;
    for (i, t) in sig.iter().enumerate() {
        if t.kind == Tk::Punct && t.text == "|" {
            if bars_at == Some(stack.len()) {
                bars_at = None;
            } else if bars_at.is_none() {
                let opens = i == 0 || sig[i - 1].is_kw("move") || !closes_operand(sig[i - 1]);
                if opens {
                    bars_at = Some(stack.len());
                }
            }
            continue;
        }
        if bars_at.is_some() {
            match t.kind {
                Tk::Open(c) => stack.push(c),
                Tk::Close(_) => {
                    stack.pop();
                }
                _ => {}
            }
            continue;
        }
        match t.kind {
            Tk::Open(c) => stack.push(c),
            Tk::Close(_) => {
                stack.pop();
            }
            Tk::Colon if stack.last().map_or(true, |c| *c == '(') && i + 1 < sig.len() => {
                // Inside a `\` pattern's items, `x: a` renames a field.
                let after_backslash = sig[..i].iter().any(|t| t.kind == Tk::Backslash);
                if !after_backslash && literal_at(&sig, i, value_position) {
                    let name = sig[i - 1].text.clone();
                    return Err(LayoutError {
                        msg: format!("a struct is built with `{name}\\`: `{name}\\ x = 1, y = 2` inline, or `{name}\\` with one field per line"),
                        span: t.span,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Does this header open a struct literal? Its last tokens before the `:`
/// are a path of non-keyword names, and what precedes the path is nothing,
/// `=`, `(`, `[`, `,`, `=>` or `return` -- expression position. `match x:`,
/// `if c:`, `impl Foo:` are governed by their keyword and never reach here.
fn literal_header(sig: &[&Token], line_start_allowed: bool) -> bool {
    literal_at(sig, sig.len() - 1, line_start_allowed)
}

/// `literal_header` for the colon at `colon` in `sig`, with the rest of the
/// line after it as evidence: after `(`, `[` or at a line's start the shape
/// `name:` is also an annotation's (`(a: i32`), so an inline literal there
/// must show a `=` or a `..` before the next `,` or closer. In the block
/// form (the colon ends the line) the body speaks for itself.
fn literal_at(sig: &[&Token], colon: usize, line_start_allowed: bool) -> bool {
    let n = colon + 1;
    if n < 2 || sig[colon].kind != Tk::Colon {
        return false;
    }
    // A block keyword anywhere before the colon governs it: `if let Some x
    // = y:` is an `if`, whatever stands last.
    if sig[..colon].iter().any(|t| t.kind == Tk::Ident && (crate::rules::BLOCK_KEYWORDS.contains(&t.text.as_str()) || t.text == "do")) {
        return false;
    }
    let mut i = n - 1;
    // The path, backwards: Ident (Dot Ident)*.
    if sig[i - 1].kind != Tk::Ident || crate::rules::is_keyword(&sig[i - 1].text) || crate::rules::BLOCK_KEYWORDS.contains(&sig[i - 1].text.as_str()) || sig[i - 1].text == "do" {
        return false;
    }
    i -= 1;
    while i >= 2 && sig[i - 1].kind == Tk::Dot && sig[i - 2].kind == Tk::Ident {
        i -= 2;
    }
    let evidence = || -> bool {
        // The colon ends the line: block form, fine.
        if colon + 1 >= sig.len() {
            return true;
        }
        // Any `=` or `..` among the fields, up to the group's closer:
        // `(PLine: indent, toks = Vec.new$)` shows its evidence second. A
        // shorthand-only body, `(Export: files, formatted)`, is a literal
        // when it holds commas and no second colon (`(a: i32, b: i32)` is a
        // parameter list).
        let mut d = 0i32;
        let mut commas = 0;
        let mut colons = 0;
        for t in &sig[(colon + 1)..] {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    if d == 0 {
                        break;
                    }
                    d -= 1;
                }
                Tk::Eq | Tk::DotDot if d == 0 => return true,
                Tk::Comma if d == 0 => commas += 1,
                Tk::Colon if d == 0 => colons += 1,
                _ => {}
            }
        }
        commas > 0 && colons == 0
    };
    // At a line's start where a value can stand, `Guess: value` can only be
    // a literal (a field declaration lives in a declaration block).
    if i == 0 {
        return line_start_allowed;
    }
    let p = sig[i - 1];
    match p.kind {
        Tk::Eq | Tk::FatArrow => true,
        Tk::Open('(') | Tk::Open('[') | Tk::Comma => evidence(),
        _ => p.is_kw("return"),
    }
}

/// A header that opens a macro body written in Harsh: `.. name! do:`.
fn macro_do_header(toks: &[Token]) -> bool {
    let sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
    let n = sig.len();
    n >= 4
        && sig[n - 1].kind == Tk::Colon
        && sig[n - 2].is_kw("do")
        && sig[n - 3].kind == Tk::Punct
        && sig[n - 3].text == "!"
        && sig[n - 4].kind == Tk::Ident
}

/// The separator an inline block of this kind writes between its items --
/// exactly the one the indented form would have inserted.
fn sep_of(kind: BlockKind) -> Tk {
    match kind {
        BlockKind::Stmts => Tk::Semi,
        _ => Tk::Comma,
    }
}

/// The block keyword governing a colon: the nearest one before it, scanning
/// backwards and stopping at an earlier colon. Scanning forwards would make
/// `if b: 1 else: 2` report `if` for the `else`'s colon.
fn opener_kw(toks: &[Token], from: usize, colon: usize, _outer: BlockKind) -> Option<&str> {
    // A closure's prototype, `|x|` / `move ||`, followed by `:`: the body
    // is a block, as after `fn f$`.
    if colon > from {
        let p = &toks[colon - 1];
        if p.kind == Tk::Punct && p.text.ends_with('|') {
            return Some("closure");
        }
        // With a return type: `|x| -> usize:`. Back over the type to a `->`
        // that follows a closing bar.
        let mut k = colon;
        while k > from {
            k -= 1;
            let t = &toks[k];
            if t.kind == Tk::Punct && t.text == "->" {
                if k > from && toks[k - 1].kind == Tk::Punct && toks[k - 1].text.ends_with('|') {
                    return Some("closure");
                }
                break;
            }
            if !(matches!(t.kind, Tk::Ident | Tk::PathSep | Tk::Dot | Tk::Lt | Tk::Gt | Tk::Open('[') | Tk::Close(']') | Tk::Open('(') | Tk::Close(')') | Tk::Comma | Tk::Lifetime) || (t.kind == Tk::Punct && matches!(t.text.as_str(), "&" | "'" | "*" | "+"))) {
                break;
            }
        }
    }
    // (A struct literal is opened with `\`, never with a colon: see
    // `check_old_marks` for the message a `Point:` gets.)
    let mut d = 0i32;
    let mut i = colon;
    while i > from {
        i -= 1;
        match toks[i].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => d -= 1,
            // A function header's own colon (a bound, a bare parameter's)
            // does not end the search for the keyword.
            Tk::Colon if d == 0 && !fn_header_colon(toks, from, i) => return None,
            Tk::Ident if d == 0 => {
                if crate::rules::BLOCK_KEYWORDS.contains(&toks[i].text.as_str())
                    || toks[i].text == "do"
                    || toks[i].text == "macro_rules"
                {
                    return Some(toks[i].text.as_str());
                }
            }
            _ => {}
        }
    }
    None
}

/// Is the `:` at `i` part of a function's header -- inside its generic list,
/// or a bare parameter's own (`fn double n: i32`)?
fn fn_header_colon(toks: &[Token], from: usize, i: usize) -> bool {
    let Some(f) = (from..i).find(|&k| toks[k].is_kw("fn")) else { return false };
    let mut p = f + 2; // past `fn` and the name
    if toks.get(p).map_or(false, |t| t.kind == Tk::Lt) {
        let mut d = 0i32;
        while p < toks.len() {
            match toks[p].kind {
                Tk::Lt => d += 1,
                Tk::Gt => d -= 1,
                _ if toks[p].text == ">>" => d -= 2,
                _ => {}
            }
            p += 1;
            if d <= 0 {
                break;
            }
        }
        if i < p {
            return true;
        }
    }
    // A bare parameter: a name right after the name (or the generics), then
    // this colon.
    toks.get(p).map_or(false, |t| t.kind == Tk::Ident) && p + 1 == i
}

/// The first colon in `[from, to)` that opens an inline block: it is not the
/// item's last token, a block keyword or a closure prototype governs it, and
/// it sits at bracket depth zero or inside parens only. Parens isolate; they
/// neither open nor close a block, so a block may be written inside one and
/// ends where the group ends. `[ .. ]` and `{ .. }` are Rust's.
fn inline_colon(toks: &[Token], from: usize, to: usize, outer: BlockKind) -> Option<(usize, &str)> {
    let last = (from..to).rev().find(|&i| !toks[i].is_comment());
    let mut stack: Vec<char> = Vec::new();
    for i in from..to {
        match toks[i].kind {
            Tk::Open(ch) => stack.push(ch),
            Tk::Close(_) => {
                stack.pop();
            }
            // At depth zero, or inside a paren -- the innermost bracket must
            // be a paren, so `[(|x|: x + 1), (|x|: x * 2)]` reads each
            // closure's block to its `)`.
            Tk::Colon if stack.last().map_or(true, |c| *c == '(') => {
                if Some(i) == last {
                    return None;
                }
                if let Some(kw) = opener_kw(toks, from, i, outer) {
                    // A declaration takes no `:` as a block mark, so a `:` in
                    // its header -- supertraits, `trait Loggable: Debug +
                    // Display`; a bound, `impl<T: Debug> Loggable for T` --
                    // belongs to the header. Read as an inline block, it
                    // swallowed the rest of the line as a body, and an
                    // empty-bodied marker trait or blanket impl could not be
                    // written (found 2026-09-27 writing Harsh Design Patterns).
                    if matches!(kw, "struct" | "enum" | "union" | "impl" | "trait" | "mod") {
                        continue;
                    }
                    // A function header's own colons: a bound in its generic
                    // list, `fn apply<F: Fn (i32) -> i32> ..`, and a bare
                    // parameter's, `fn double n: i32 -> i32: n * 2` -- read as
                    // the opener, they made broken Rust (found by the cheat
                    // sheet's check, 2026-10-03).
                    if kw == "fn" && fn_header_colon(toks, from, i) {
                        continue;
                    }
                    return Some((i, kw));
                }
            }
            // `Point\ x = 1, y = 2` inline: a literal, or an inline
            // declaration `struct Point\ x: f64` -- unless it is a pattern
            // (`let Point\ x, y = p`, `Point\ x, .. =>`), which stays in
            // its line and is respelled by the emitter.
            Tk::Backslash if stack.last().map_or(true, |c| *c == '(') => {
                if Some(i) == last {
                    return None;
                }
                if !pattern_backslash(toks, from, to, i) {
                    return Some((i, "lit"));
                }
            }
            _ => {}
        }
    }
    None
}

/// Is the `\` at `i` a pattern's -- after `let` (or `if let`, `while
/// let`, `for`) before the `=` / `in`, or before a `=>` on its line?
pub fn pattern_backslash(toks: &[Token], from: usize, to: usize, i: usize) -> bool {
    let sig: Vec<usize> = (from..to).filter(|&k| !toks[k].is_comment()).collect();
    let pos = sig.iter().position(|&k| k == i).unwrap_or(0);
    // `let` / `for` before it, with no `=` / `in` at depth zero between.
    let mut d = 0i32;
    let mut binder = false;
    for &k in &sig[..pos] {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Eq if d == 0 => binder = false,
            Tk::Ident if toks[k].is_kw("let") || toks[k].is_kw("for") => binder = true,
            Tk::Ident if toks[k].is_kw("in") && d == 0 => binder = false,
            _ => {}
        }
    }
    if binder {
        return true;
    }
    // The `\\` that opens a match's arms, or a `!` macro's brace call
    // (`hm!\\ 1 => "a", 2 => "b"`), has `=>` after it too -- its arms' -- and is
    // an opener, not a pattern's. It was read as a pattern until 2026-09-20,
    // so an inline `match n\\` only worked where the pattern path happened to
    // emit the same braces, and closed early at an or-pattern's `|`.
    {
        let mut d = 0i32;
        let mut open_match: Option<i32> = None;
        for &k in &sig[..pos] {
            match toks[k].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if open_match.map_or(false, |m| d < m) {
                        open_match = None;
                    }
                }
                Tk::FatArrow | Tk::Backslash if open_match == Some(d) => open_match = None,
                Tk::Ident if toks[k].is_kw("match") => open_match = Some(d),
                _ => {}
            }
        }
        if open_match == Some(d) {
            return false;
        }
        if pos >= 2 {
            let (bang, name) = (&toks[sig[pos - 1]], &toks[sig[pos - 2]]);
            if bang.text == "!" && name.kind == Tk::Ident && name.span.hi == bang.span.lo {
                return false;
            }
        }
    }
    // A `=>` after it at depth zero: a match arm's pattern.
    let mut d = 0i32;
    for &k in &sig[(pos + 1)..] {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                if d == 0 {
                    // Out of the group the `\` sits in; keep scanning.
                    continue;
                }
                d -= 1;
            }
            Tk::FatArrow if d == 0 => return true,
            Tk::Eq if d == 0 => return false,
            _ => {}
        }
    }
    false
}

/// Expand a logical line's inline blocks into the tree an indented block would
/// have produced. Returns one node per top-level item.
fn expand_inline(toks: &[Token], from: usize, to: usize, kind: BlockKind, proto: &Line) -> Result<Vec<Node>, LayoutError> {
    let sep = sep_of(kind);
    let mut out = Vec::new();
    let mut start = from;
    let mut d = 0i32;
    let mut i = from;
    // Split into items at this block's own separator.
    let mut items: Vec<(usize, usize)> = Vec::new();
    while i < to {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            // A `;` that ends the whole inline block is the written one --
            // "discard this block's tail value" -- and stays with its
            // statement, exactly as it does on the last line of an indented
            // block: `do: f$;` is `{ f(); }`, not `{ f() }`.
            Tk::Semi if d == 0 && sep == Tk::Semi && toks[(i + 1)..to].iter().all(|t| t.is_comment()) => {
                items.push((start, i + 1));
                start = to;
            }
            ref k if d == 0 && *k == sep => {
                items.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < to {
        items.push((start, to));
    }

    for (a, b) in items {
        if a >= b {
            continue;
        }
        out.extend(expand_item(toks, a, b, kind, proto)?);
    }
    Ok(out)
}

/// One item, which may itself open an inline block.
fn expand_item(toks: &[Token], from: usize, to: usize, outer: BlockKind, proto: &Line) -> Result<Vec<Node>, LayoutError> {
    let Some((colon, kw)) = inline_colon(toks, from, to, outer) else {
        return Ok(vec![Node::Line(sub_line(toks, from, to, proto))]);
    };
    let header = sub_line(toks, from, colon + 1, proto);
    let kind = classify(&header.toks, outer);

    // Where the body ends: at `else` for an `if`, at a foreign separator, or at
    // the end of the item.
    let own = sep_of(kind);
    let mut d = 0i32;
    let mut end = to;
    // Each nested inline `if` inside the body claims one `else`, so the first
    // unclaimed one is ours. This is what makes `if a: if b: 1 else: 2 else: 3`
    // bind each `else` to the nearest open `if`.
    let mut pending_if = 0usize;
    // A `)` taking the depth below zero closes the group the block was
    // opened in: the block owns no token past it.
    let mut group_close: Option<usize> = None;
    for i in (colon + 1)..to {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                d -= 1;
                if d < 0 {
                    end = i;
                    group_close = Some(i);
                    break;
                }
            }
            // Any `if` in the body claims one `else`, whether it is written
            // inline or with braces.
            Tk::Ident if d == 0 && toks[i].text == "if" => pending_if += 1,
            Tk::Ident if d == 0 && toks[i].text == "else" && kw == "if" => {
                if pending_if > 0 {
                    pending_if -= 1;
                    continue;
                }
                end = i;
                break;
            }
            ref k if d == 0 && *k != own && matches!(k, Tk::Semi | Tk::Comma) => {
                end = i;
                break;
            }
            _ => {}
        }
    }

    // An inline block holds one expression -- one rule, no separator. A
    // `;` inside it (other than one ending the whole line, which discards
    // the tail value) means several statements were meant, and the layout
    // has no way to say where such a block ends: `A => do: f(); g(), B => 2`
    // puts `g()` outside the arm. Braces say it, or the indented form.
    // And a `{` right after the colon opens a second block inside the
    // first: `if c: { .. }` is `if c { { .. } }`, and with an `else` the
    // nesting goes wrong. Braces open the block on their own.
    if let Some(t) = toks[(colon + 1)..to].iter().find(|t| !t.is_comment()) {
        if t.kind == Tk::Open('{') {
            return Err(LayoutError {
                msg: "braces already open a block; write `if c { .. }`, not `if c: { .. }`".into(),
                span: t.span,
            });
        }
    }
    // The whole item is looked at, not just the body: a `;` after an arm's
    // inline block is the same mistake. Inside a group, the group's `)`
    // bounds the item.
    let stop = group_close.unwrap_or(to);
    let mut d = 0i32;
    for i in (colon + 1)..stop {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Semi if d == 0 && i + 1 < stop && !toks[(i + 1)..stop].iter().all(|t| t.is_comment()) => {
                return Err(LayoutError {
                    msg: "an inline block holds one expression; for several statements, use braces on one line, `if c { f(); g() }`, or the indented form".into(),
                    span: toks[i].span,
                });
            }
            _ => {}
        }
    }

    let body = expand_inline(toks, colon + 1, end, kind, proto)?;
    // The rest of the statement after the group's `)` is the block's tail,
    // itself expanded: it may open another block, `(|p|: a) <- map (|q|: b)`.
    let tail = match group_close {
        Some(c) => expand_item(toks, c, to, outer, proto)?,
        None => Vec::new(),
    };
    let mut out = vec![Node::Block(Block { header, arrow_opener: false, kind, body, tail })];
    // Anything after the body -- typically `else: ..` -- is a sibling.
    if group_close.is_none() && end < to {
        out.extend(expand_item(toks, end, to, outer, proto)?);
    }
    Ok(out)
}

fn sub_line(toks: &[Token], from: usize, to: usize, proto: &Line) -> Line {
    Line {
        toks: toks[from..to].to_vec(),
        comments: Vec::new(),
        blank_before: 0,
        indent: proto.indent,
        tail_of_block: false,
    }
}

/// The logical lines of a token stream, before any validation: physical
/// lines merged by the two layout rules, nothing rejected. This is the entry
/// point for tools that read structure from a buffer that may be mid-edit --
/// the language server -- and must see the same lines the transpiler sees.
pub fn lines(toks: Vec<Token>) -> Vec<Line> {
    logical_lines(physical_lines(toks))
}

/// Whether a logical line opens a block: `Some(true)` for a trailing `=>`;
/// `Some(false)` for a trailing `:`, a line-final `\` (a literal's field
/// list beneath) or a declaration header with no mark (`struct Point`);
/// `None` otherwise.
pub fn opens(toks: &[Token]) -> Option<bool> {
    opens_block(toks)
}

pub fn build(toks: Vec<Token>) -> Result<Vec<Node>, LayoutError> {
    let arities = crate::juxt::collect_arities(&toks);
    build_with(toks, &arities)
}

/// Harsh's own declarative macros are defined with `macro_rules~` and Rust's
/// with `macro_rules!` (2026-09-17: two worlds, `docs/dev/MACRO-DESIGN.md`).
/// Everything downstream was written for the `!` spelling, so the mark is
/// normalised here, once, at the door: from this point a definition is a
/// definition and the rest of the pipeline does not care which world wrote
/// it. The token keeps its span, so errors still point at the `~` the author
/// typed.
///
/// A call is marked the same way -- `twice~ 21` against `println! "…"` -- so a
/// reader and the transpiler can tell the two worlds apart without hunting
/// for the definition. Harsh has no `~` operator, and the mark is written
/// tight against the name, so there is nothing else it could be.
///
/// Any `~` call left after expansion is a call to a macro that was never
/// defined in Harsh. It is normalised to `!` so the rest of the pipeline sees
/// one shape, and rustc reports the missing macro by its own name.
pub fn normalise_macro_mark(toks: &mut [Token]) {
    for i in 1..toks.len() {
        let tight = toks[i - 1].span.hi == toks[i].span.lo;
        let after_name = toks[i - 1].kind == Tk::Ident;
        if toks[i].text == "~" && after_name && (tight || toks[i - 1].is_kw("macro_rules")) {
            toks[i].text = "!".to_string();
            toks[i].tilde = true;
        }
    }
}

/// Every identifier a file binds at the top level or in a `let`: the names an
/// expansion must not silently capture. Used by `mac::respell`.
///
/// Expansion belongs to the *transpile* path, not here: `hrs fmt` and the
/// editor read a file through `build_with` too, and formatting must show the
/// author their own macro rather than its expansion.
pub fn names_in_scope(toks: &[Token]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        let binds = t.is_kw("let") || t.is_kw("const") || t.is_kw("static") || t.is_kw("fn");
        if !binds {
            continue;
        }
        let mut k = i + 1;
        if toks.get(k).map_or(false, |x| x.is_kw("mut")) {
            k += 1;
        }
        if let Some(n) = toks.get(k) {
            if n.kind == Tk::Ident && !out.contains(&n.text) {
                out.push(n.text.clone());
            }
        }
    }
    out
}

/// Rust's top level holds items only -- `fn`, `struct`, `enum`, `impl`,
/// `trait`, `use`, `mod`, `const`, `static`, `type`, their attributes -- so a
/// statement there is an error, said plainly (the user, 2026-09-27: a
/// top-level `let x = f 3 2` used to go through untouched, Harsh and all, and
/// the Converter showed broken Rust). What stays allowed, as in Rust: any
/// item, attributes `#[…]` and `#![…]`, and a macro call `name!` or `name~`,
/// which may expand to items -- rustc, or the `~` expansion, has the last
/// word. Called where a file is transpiled; a notebook cell, a hole and a doc
/// example are wrapped in a function first, so statements are at home there.
pub fn check_top_level(nodes: &[Node]) -> Result<(), LayoutError> {
    for n in nodes {
        let toks = match n {
            Node::Line(l) => &l.toks,
            Node::Block(b) => &b.header.toks,
            Node::Group(_) => continue,
        };
        let Some(first) = toks.first() else { continue };
        let what = match first.kind {
            Tk::Int | Tk::Float | Tk::Str | Tk::Char => Some("an expression".to_string()),
            Tk::Ident => {
                let w = first.text.as_str();
                let macro_call = toks.get(1).map_or(false, |t| t.text == "!" || t.text == "~");
                if matches!(w, "let" | "for" | "while" | "loop" | "if" | "match" | "return" | "break" | "continue") {
                    Some(format!("a `{w}`"))
                } else if macro_call || is_item_word(w) {
                    None
                } else {
                    Some("an expression".to_string())
                }
            }
            _ => None,
        };
        if let Some(what) = what {
            // For a `let`, rustc's own hint too: a value for the whole
            // program is a `const` or a `static`.
            let global = if what == "a `let`" { "; or, for a value of the whole program, `const` or `static`" } else { "" };
            return Err(LayoutError {
                msg: format!(
                    "{what} at the top level: Rust's top level holds only items (`fn`, `struct`, `enum`, `impl`, `use`, `const` …); it belongs inside a function -- `fn main$:`, for one{global}"
                ),
                span: first.span,
            });
        }
    }
    Ok(())
}

/// A word an item can begin with, keywords and Rust's contextual ones.
fn is_item_word(w: &str) -> bool {
    matches!(
        w,
        "pub" | "fn" | "struct" | "enum" | "union" | "impl" | "trait" | "type" | "use" | "mod" | "const" | "static"
            | "extern" | "unsafe" | "async" | "crate" | "auto" | "default" | "macro_rules" | "safe"
    )
}

/// Build with arities known from beyond this file -- the driver collects them
/// across the project so `$` works on functions defined in other modules.
pub fn build_with(
    toks: Vec<Token>,
    arities: &std::collections::HashMap<String, usize>,
) -> Result<Vec<Node>, LayoutError> {
    let mut toks = toks;
    normalise_macro_mark(&mut toks);
    let mut lines = logical_lines(physical_lines(toks));
    // The pipes become ordinary calls (or closures) before anything else
    // looks at the tokens, so the rest of the pipeline needs no knowledge of
    // them. Partials bound by `let` are remembered so pipes compose.
    let mut partials = Vec::with_capacity(lines.len());
    let scopes = crate::juxt::pipe_lines(&lines.iter().map(|l| (l.indent, l.toks.as_slice())).collect::<Vec<_>>());
    for (l, scope) in lines.iter_mut().zip(&scopes) {
        // `f$` first: it is a synthetic `()` by the time the pipes look.
        // `a .* b` first: what it becomes is ordinary tokens to all the rest.
        // `||+ 1||` first: a section is an ordinary closure to all the rest.
        let toks = crate::juxt::rewrite_sections(&l.toks)
            .and_then(|t| crate::juxt::rewrite_compose(&t))
            .map_err(|e| LayoutError { msg: e.msg, span: e.span })?;
        let toks = crate::juxt::rewrite_dotted(&toks);
        // `a[i, j]`: the axes become the tuple Rust's `Index` takes.
        let toks = crate::juxt::rewrite_comma_index(&toks);
        let toks = crate::juxt::rewrite_dollar(&toks)
            .map_err(|e| LayoutError { msg: e.msg, span: e.span })?;
        let toks = scope.rewrite(&toks, arities, &mut partials)
            .map_err(|e| LayoutError { msg: e.msg, span: e.span })?;
        // `f<>` last: the pipes have treated it as the one function it is.
        l.toks = crate::juxt::rewrite_each(&toks)
            .map_err(|e| LayoutError { msg: e.msg, span: e.span })?;
    }
    let lines = lines;
    check_braces(&lines)?;
    check_group_lines(&lines)?;
    check_continuations(&lines)?;
    let mut idx = 0usize;
    let nodes = build_block(&lines, &mut idx, 0, BlockKind::Items, &mut Vec::new())?;
    check_semis(&nodes, BlockKind::Items)?;
    check_juxt(&nodes, BlockKind::Items)?;
    check_else(&nodes)?;
    check_bare_closure_chain(&nodes)?;
    Ok(nodes)
}

/// Words that only ever begin a statement or an item. A physical line that
/// starts with one of them but is indented past the statement above is a
/// continuation by rule two -- and `let x = 1 let y = 2` is nonsense -- so
/// it can only be a misaligned statement. `if`, `match`, `for` and the rest
/// are not here: `let d =` / `if c:` is a continuation on purpose.
const STATEMENT_KEYWORDS: [&str; 12] = [
    "let", "fn", "struct", "enum", "impl", "trait", "mod", "use", "pub", "const", "static", "type",
];

/// Braces hold a block on one line. A `{ .. }` that opens and closes on
/// different lines is an error naming `:` / `do:` -- two syntaxes for one
/// block across files is the drift the language rejects. Two exemptions,
/// where the braces are not a block: a hole in markup or a tree (those lines
/// are `dsl`-flagged and not read here; a hole's own fragment is), and a
/// brace group handed as an argument, `json! ({ .. })`. And a struct is
/// built with `Name\\ field = value`, so `Name { field: value }` is an error
/// even on one line; a pattern, `let Name { x, y } = p`, keeps its braces.
fn check_braces(lines: &[Line]) -> Result<(), LayoutError> {
    for l in lines {
        let t = &l.toks;
        let mut i = 0;
        while i < t.len() {
            if t[i].kind != Tk::Open('{') || t[i].synthetic {
                i += 1;
                continue;
            }
            let Some(j) = matching_close(t, i) else { break };
            let prev = (0..i).rev().find(|&k| !t[k].is_comment()).map(|k| &t[k]);
            // A brace group as an argument: `f ({ .. })`, `[ { .. }, { .. } ]`.
            let argument = prev.map_or(false, |p| matches!(p.kind, Tk::Open('(') | Tk::Open('[') | Tk::Comma));
            // A struct literal, `Name { .. }`: a path before the brace, not
            // preceded by a keyword, and not a pattern (a `let`/`if let`/`for`
            // before it, or a `=>` or `:` after it).
            // A struct pattern is written `P\ x, y` -- the braced pattern
            // was a second spelling, accepted in some places and refused in
            // others, and is removed (the user, 2026-10-04).
            if let Some(name) = braced_pattern(t, i, j) {
                return Err(LayoutError {
                    msg: format!("a pattern is written with `\\`: `{name}\\ x, y`, `{name}\\ x: px, ..` for a rename; nested in another pattern it is isolated, `({name}\\ x)`"),
                    span: t[i].span,
                });
            }
            let literal = !argument && literal_brace(t, i, j);
            // Over several lines when a token between the braces begins a
            // line -- the layout's own notion. A string continued with `\`
            // spans physical lines inside one token, and the `}` after it
            // begins no line: the block is on one line (found 2026-09-25, the
            // converter's field-value gap; `line` records where the string
            // ends, which a comparison of physical lines tripped on).
            let spans_lines = t[(i + 1)..=j].iter().any(|x| x.line_start.is_some());
            if literal {
                let name: String = literal_path(t, i).iter().map(|k| t[*k].text.clone()).collect::<Vec<_>>().join("");
                return Err(LayoutError {
                    msg: format!("a struct is built with `{name}\\`: `{name}\\ x = 1, y = 2` inline, or `{name}\\` with one field per line beneath; braces build nothing"),
                    span: t[i].span,
                });
            }
            // A block right after a name, `myfunc { let u = 3; u * u }`:
            // Rust reads braces after a name as a struct literal, so it
            // passed through broken. A block passed as an argument is
            // isolated like any argument (the user, 2026-10-04).
            if !literal && !argument {
                if let Some(name) = block_after_name(t, i, j) {
                    // Fields inside -- `name: value` at the top -- it is a
                    // struct literal: say how Harsh builds one.
                    let fields = {
                        let mut d = 0i32;
                        let mut found = false;
                        for k in (i + 1)..j {
                            match t[k].kind {
                                Tk::Open(_) => d += 1,
                                Tk::Close(_) => d -= 1,
                                Tk::Colon if d == 0 && t[k - 1].kind == Tk::Ident => found = true,
                                _ => {}
                            }
                        }
                        found
                    };
                    if fields {
                        return Err(LayoutError {
                            msg: format!("a struct is built with `{name}\\`: `{name}\\ x = 1, y = 2` inline, or `{name}\\` with one field per line beneath; braces build nothing"),
                            span: t[i].span,
                        });
                    }
                    return Err(LayoutError {
                        msg: format!("a block passed as an argument is isolated, like any argument: `{name} ({{ … }})` -- braces right after a name are a struct literal to Rust, and Harsh builds a struct with `\\`"),
                        span: t[i].span,
                    });
                }
            }
            if spans_lines && !argument {
                let form = match prev.map(|p| &p.kind) {
                    Some(Tk::Punct) if prev.map_or(false, |p| p.text == "!") => "a Rust macro's body stays on its braces, `name! { … }`, as the macro reads it, with Harsh in holes `@: … :@`; a Harsh block is `:` or `do:` with the body beneath",
                    Some(Tk::FatArrow) => "an arm's block over several lines is `=> do:` with the body beneath",
                    _ => "a block over several lines is written with `:` or `do:` and the body beneath; braces hold a block on one line",
                };
                return Err(LayoutError { msg: form.into(), span: t[i].span });
            }
            i += 1;
        }
    }
    Ok(())
}

/// The token indices of the path right before the `{` at `open`, if any:
/// `Point`, `Message.Move`, `Self`.
fn literal_path(t: &[Token], open: usize) -> Vec<usize> {
    let mut path = Vec::new();
    let mut k = open;
    while k > 0 {
        let p = &t[k - 1];
        if p.is_comment() {
            k -= 1;
            continue;
        }
        if p.kind == Tk::Ident && !crate::rules::is_keyword(&p.text) && !crate::rules::BLOCK_KEYWORDS.contains(&p.text.as_str()) && p.text != "do" {
            path.push(k - 1);
            k -= 1;
            if k > 0 && t[k - 1].kind == Tk::Dot {
                k -= 1;
                continue;
            }
            break;
        }
        break;
    }
    path.reverse();
    path
}

/// `P { x, y }` as a pattern: a name right before non-empty braces, and after
/// them -- past the brackets around them -- a `=`, `=>`, `in`, or a closure's
/// `|`. Returns the name.
fn braced_pattern(t: &[Token], open: usize, close: usize) -> Option<String> {
    let prev = (0..open).rev().find(|&k| !t[k].is_comment())?;
    let p = &t[prev];
    if p.kind != Tk::Ident || crate::rules::is_keyword(&p.text) {
        return None;
    }
    if t[(open + 1)..close].iter().all(|x| x.is_comment()) {
        return None;
    }
    let mut d = 0i32;
    for x in &t[(close + 1)..] {
        match x.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Eq | Tk::FatArrow if d <= 0 => return Some(p.text.clone()),
            Tk::Ident if d <= 0 && x.text == "in" => return Some(p.text.clone()),
            Tk::Punct if d <= 0 && x.text == "|" => return Some(p.text.clone()),
            Tk::Semi => return None,
            Tk::Ident if d == 0 && matches!(x.text.as_str(), "else" | "if") => return None,
            _ => {}
        }
        if d < -1 {
            return None;
        }
    }
    None
}

/// A block written right after a name, `name { … }` in an expression: a
/// non-keyword name right before non-empty braces that are not a block
/// keyword's body (`if c {`, `while x {`), not a pattern (`let P { x, y } =
/// p`, `P { x } =>`), not a declaration. Returns the name.
fn block_after_name(t: &[Token], open: usize, close: usize) -> Option<String> {
    // `Empty {}` is a record with no fields -- a value, never a block.
    if t[(open + 1)..close].iter().all(|x| x.is_comment()) {
        return None;
    }
    let prev = (0..open).rev().find(|&k| !t[k].is_comment())?;
    let p = &t[prev];
    if p.kind != Tk::Ident || crate::rules::is_keyword(&p.text) || crate::rules::BLOCK_KEYWORDS.contains(&p.text.as_str()) {
        return None;
    }
    if matches!(p.text.as_str(), "else" | "move" | "async" | "unsafe" | "loop" | "try" | "const" | "static" | "dyn" | "where" | "in") {
        return None;
    }
    // A closure's parameter pattern, `|Point { x, y }| x + y`.
    if t.get(close + 1).map_or(false, |a| a.kind == Tk::Punct && a.text == "|") {
        return None;
    }
    if let Some(a) = t.get(close + 1) {
        if matches!(a.kind, Tk::FatArrow | Tk::Colon | Tk::Eq) {
            return None;
        }
    }
    // A pattern at any depth: a `let` or `for` before the braces and its
    // `=` or `in` after them -- `let ((a, b), Point { x, .. }) = q`.
    if t[..open].iter().any(|x| x.is_kw("let") || x.is_kw("for"))
        && t[(close + 1)..].iter().any(|x| x.kind == Tk::Eq || x.is_kw("in"))
    {
        return None;
    }
    let mut d = 0i32;
    for k in (0..prev).rev() {
        match t[k].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                if d == 0 {
                    break;
                }
                d -= 1;
            }
            Tk::Ident if d == 0 && matches!(t[k].text.as_str(), "if" | "while" | "match" | "for" | "loop" | "unsafe" | "let" | "struct" | "enum" | "union" | "impl" | "trait" | "mod" | "fn" | "extern" | "macro_rules") => return None,
            // `let a = myfunc {`: what precedes the `=` is the binding.
            Tk::Semi | Tk::FatArrow | Tk::Eq if d == 0 => break,
            _ => {}
        }
    }
    Some(p.text.clone())
}

/// Is the brace at `open` (closing at `close`) a struct literal's?
/// `Name { field: value }` where a value can stand, with no block keyword
/// earlier on the line and nothing after the brace that makes it a pattern.
fn literal_brace(t: &[Token], open: usize, close: usize) -> bool {
    let path = literal_path(t, open);
    let Some(&first) = path.first() else { return false };
    // What precedes the path decides whether a value can stand here: `=`,
    // `(`, `[`, `,`, `=>`, `return`, or the line's start. After `<-` it is a
    // field (`p <- kind {` closes a `match`); after a keyword it is a
    // pattern (`let Point {`) or a block (`match x {`).
    let before = (0..first).rev().find(|&k| !t[k].is_comment()).map(|k| &t[k]);
    match before {
        None => {}
        Some(b) => {
            let ok = matches!(b.kind, Tk::Eq | Tk::Open('(') | Tk::Open('[') | Tk::Comma | Tk::FatArrow) || b.is_kw("return");
            if !ok {
                return false;
            }
        }
    }
    // A block keyword earlier on the line at depth zero -- `if let Some x =
    // parens {` -- makes the brace that keyword's body, not a literal.
    let mut d = 0i32;
    for k in (0..first).rev() {
        match t[k].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                if d == 0 {
                    break;
                }
                d -= 1;
            }
            Tk::Ident if d == 0 && matches!(t[k].text.as_str(), "if" | "while" | "match" | "for" | "loop" | "unsafe") => return false,
            Tk::Semi if d == 0 => break,
            _ => {}
        }
    }
    // What follows the close: `=>` (a match pattern), `:` (a parameter
    // pattern), or -- at depth zero, past the brackets a tuple pattern
    // puts around it -- a `=` that makes the whole thing a binding pattern,
    // `let ((a, b), Point { x, y }) = …`.
    if let Some(a) = t.get(close + 1) {
        if matches!(a.kind, Tk::FatArrow | Tk::Colon) {
            return false;
        }
    }
    let mut d = 0i32;
    for x in &t[(close + 1)..] {
        match x.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                if d == 0 {
                    // Still inside the pattern's brackets: keep looking.
                    continue;
                }
                d -= 1;
            }
            Tk::Eq if d == 0 => return false,
            Tk::FatArrow if d == 0 => return false,
            Tk::Semi | Tk::Colon | Tk::LArrow => break,
            _ => {}
        }
    }
    // The body is fields: `name: value`, `name`, `..base`. An empty pair,
    // `Empty {}` -- a struct declared with `{}` -- has nothing to respell.
    let inner = &t[(open + 1)..close];
    if inner.is_empty() {
        return false;
    }
    let sig: Vec<&Token> = inner.iter().filter(|x| !x.is_comment()).collect();
    matches!(sig.first().map(|x| &x.kind), Some(Tk::Ident) | Some(Tk::DotDot))
        && (sig.len() == 1 || sig.iter().any(|x| x.kind == Tk::Colon || x.kind == Tk::Comma || x.kind == Tk::DotDot))
}

/// Parens isolate; they do not suspend the layout. A physical line inside
/// an open `(` follows the column rules as everywhere: it indents past the
/// line that opened the group, or it is the `)` that closes it (the paren
/// block's tail, at the opener's column). `[ .. ]` and `{ .. }` are Rust's
/// and their insides are not read.
fn check_group_lines(lines: &[Line]) -> Result<(), LayoutError> {
    for l in lines {
        // Each open bracket with the indent of the line it was opened on.
        let mut stack: Vec<(char, usize)> = Vec::new();
        let mut line_indent = l.indent;
        for (i, t) in l.toks.iter().enumerate() {
            // A synthetic token (the pipes', `$`'s) has a borrowed position.
            if let Some(ind) = t.line_start.filter(|_| !t.synthetic && !t.dollar) {
                if i > 0 {
                    if let Some(&(ch, opened_at)) = stack.last() {
                        if ch == '(' && !matches!(t.kind, Tk::Close(_)) && ind <= opened_at && !t.is_comment() {
                            return Err(LayoutError {
                                msg: format!(
                                    "column {ind} is not inside the group opened at column {opened_at}: a line inside `( .. )` indents past the line that opened it, or is the `)` that closes it"
                                ),
                                span: t.span,
                            });
                        }
                    }
                }
                line_indent = ind;
            }
            match t.kind {
                Tk::Open(ch) => stack.push((ch, line_indent)),
                Tk::Close(_) => {
                    stack.pop();
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn check_continuations(lines: &[Line]) -> Result<(), LayoutError> {
    for l in lines {
        let mut d = 0i32;
        for (i, t) in l.toks.iter().enumerate() {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                _ => {}
            }
            if i == 0 || d != 0 || t.line_start.is_none() {
                continue;
            }
            // A bare `return` or `break` returns nothing (the user's ruling,
            // 2026-12-01): a deeper line after it is not its value. Which
            // one was meant -- the value on the `return` line, or a line at
            // the `return`'s level -- is the writer's, so every tool refuses
            // it, `hrs fmt` included.
            {
                let mut sig = l.toks[..i].iter().rev().filter(|p| !p.is_comment());
                let last = sig.next();
                let kw = match last {
                    Some(p) if p.is_kw("return") || p.is_kw("break") => Some(p),
                    Some(p) if p.kind == Tk::Lifetime => sig.next().filter(|q| q.is_kw("break")),
                    _ => None,
                };
                if let Some(kw) = kw {
                    let what = kw.text.clone();
                    return Err(LayoutError {
                        msg: format!(
                            "`{what}` alone {} nothing, so the indented line after it has no meaning: write `{what} value` on one line to {} a value, or put the line at the `{what}`'s level",
                            if what == "return" { "returns" } else { "breaks with" },
                            if what == "return" { "return" } else { "break with" }
                        ),
                        span: t.span,
                    });
                }
            }
            if t.kind != Tk::Ident {
                continue;
            }
            if !STATEMENT_KEYWORDS.contains(&t.text.as_str()) {
                continue;
            }
            // `if let` / `while let` / `&& let` chains may break before `let`.
            let prev = l.toks[..i].iter().rev().find(|p| !p.is_comment());
            if t.text == "let"
                && prev.map_or(false, |p| {
                    (p.kind == Tk::Ident && (p.text == "if" || p.text == "while"))
                        || (p.kind == Tk::Punct && (p.text == "&&" || p.text == "||"))
                })
            {
                continue;
            }
            let head: String = l
                .toks
                .iter()
                .take_while(|p| p.line_start.is_none() || std::ptr::eq(*p, &l.toks[0]))
                .take(2)
                .map(|p| p.text.clone())
                .collect::<Vec<_>>()
                .join(" ");
            return Err(LayoutError {
                msg: format!(
                    "`{}` starts a statement, but this line is indented past the statement above; align it with `{}` at column {}, or indent it under a block opener",
                    t.text, head, l.indent
                ),
                span: t.span,
            });
        }
    }
    Ok(())
}

/// A block opened by a bare closure header -- `map |x|:` with no isolating
/// paren -- ends its statement. A following line that begins `<-` was meant to
/// continue the chain, but there is nothing left to attach it to. The fix is
/// the isolated form, `map (|x|: .. )`, whose `)` says where the closure ends.
fn check_bare_closure_chain(nodes: &[Node]) -> Result<(), LayoutError> {
    let ends_in_closure = |toks: &[Token]| -> bool {
        let sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
        let mut i = sig.len();
        if i > 0 && sig[i - 1].kind == Tk::Colon {
            i -= 1;
        }
        if i > 0 && sig[i - 1].is_kw("do") {
            i -= 1;
        }
        i > 0 && sig[i - 1].kind == Tk::Punct
            && (sig[i - 1].text == "|" || sig[i - 1].text == "||")
    };
    let mut prev_bare_closure = false;
    for n in nodes {
        match n {
            Node::Line(l) => {
                let first = l.toks.iter().find(|t| !t.is_comment());
                if prev_bare_closure && first.map(|t| t.kind == Tk::LArrow).unwrap_or(false) {
                    return Err(LayoutError {
                        msg: "a chain cannot continue after a bare closure block; \
                              isolate the closure in parens, `f (|x|: ..) <- ..`, \
                              so the `)` says where it ends"
                            .into(),
                        span: first.unwrap().span,
                    });
                }
                // Anywhere else, a line that begins with `<-` stands at its
                // statement's own column and continues nothing (H7, second
                // case, found building Docreview: it became a Rust
                // statement starting with `.`).
                if first.map(|t| t.kind == Tk::LArrow).unwrap_or(false) {
                    return Err(LayoutError {
                        msg: "a line starting with `<-` continues a chain: indent it under the statement it continues".into(),
                        span: first.unwrap().span,
                    });
                }
                prev_bare_closure = false;
            }
            Node::Group(g) => {
                check_bare_closure_chain(&g.body)?;
                prev_bare_closure = false;
            }
            Node::Block(b) => {
                check_bare_closure_chain(&b.body)?;
                // Bare means: closure header, and no tail -- an isolated one
                // has its `)` and chain in the tail already.
                prev_bare_closure = ends_in_closure(&b.header.toks) && b.tail.is_empty();
            }
        }
    }
    Ok(())
}

thread_local! {
    static LEGACY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Read an `else:` under the line that holds its `if` -- layout only, its
/// meaning plain -- for the one tool that fixes layout: `hrs fmt` (the
/// user's separation, 2026-11-30: `hrs check`/`hrs build` refuse it, `hrs
/// fmt` rewrites it). A literal unisolated in a collection is a syntax error
/// for every tool: its meaning is not plain.
pub fn with_legacy<T>(f: impl FnOnce() -> T) -> T {
    let before = LEGACY.with(|l| l.replace(true));
    let r = f();
    LEGACY.with(|l| l.set(before));
    r
}

fn legacy() -> bool {
    LEGACY.with(|l| l.get())
}

/// The column an `else` answering the block headed by `toks` must take: the
/// `if`'s own (the user's rule, 2026-11-29). A header that begins with
/// `else` (`else if c:`) is answered under that `else`.
fn if_col(toks: &[Token]) -> Option<usize> {
    let first = toks.iter().find(|t| !t.is_comment())?;
    let col_of = |t: &Token| -> Option<usize> {
        let ls = toks.iter().rev().find(|x| x.line == t.line && x.line_start.is_some() && x.span.lo <= t.span.lo)?;
        Some(ls.line_start? + (t.span.lo - ls.span.lo) as usize)
    };
    // The `if` that opens the block: at depth zero, or at the depth of a
    // group left open at the header's end.
    let mut d = 0i32;
    let mut ifs: Vec<(i32, &Token)> = Vec::new();
    for t in toks {
        match t.kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Ident if t.text == "if" => ifs.push((d, t)),
            _ => {}
        }
    }
    let t = ifs.iter().rev().find(|&&(k, _)| k == 0 || k == d)?.1;
    // `else if c:` on one line is its chain's: answered under the `else`.
    // An `if` on a line of its own after `else` answers under itself.
    if first.is_kw("else") && t.line == first.line {
        return col_of(first);
    }
    col_of(t)
}

/// An `else` must follow a block whose *header* opens an if-chain. Mixing the
/// inline and multi-line forms otherwise orphans it:
///
/// ```text
/// if n == 1: 10
/// else: if n == 2: 20     <- the inner if closes at end of line
/// else: 30                <- nothing left for this to attach to
/// ```
fn check_else(nodes: &[Node]) -> Result<(), LayoutError> {
    // The header opens an `if` when an `if` stands at its effective top
    // level: depth zero, or the depth of a group left open at the header's
    // end -- a block opened inside a paren group, `( if c:`.
    let opens_if = |toks: &[Token]| -> bool {
        let mut d = 0i32;
        let mut ifs: Vec<i32> = Vec::new();
        for t in toks {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Ident if t.text == "if" => ifs.push(d),
                _ => {}
            }
        }
        ifs.iter().any(|&k| k == 0 || k == d)
    };
    let mut prev_opens_if = false;
    let mut prev_header: Option<&Vec<Token>> = None;
    for n in nodes {
        let toks = match n {
            Node::Line(l) => &l.toks,
            Node::Block(b) => &b.header.toks,
            Node::Group(g) => {
                check_else(&g.body)?;
                prev_opens_if = false;
                continue;
            }
        };
        let first = toks.iter().find(|t| !t.is_comment());
        let is_else = first.map(|t| t.is_kw("else")).unwrap_or(false);
        if is_else && !prev_opens_if {
            return Err(LayoutError {
                msg: "this `else` has no `if` to attach to; the preceding block \
                      closed at the end of its line"
                    .into(),
                span: first.unwrap().span,
            });
        }
        // `else:` under its `if` (the user's rule, 2026-11-29; the old
        // placement, under the line that holds the `if`, refused from 0.11.0).
        if is_else && !legacy() {
            let e = first.unwrap();
            if let (Some(want), Some(col)) = (prev_header.and_then(|t| if_col(t)), e.line_start) {
                if col != want {
                    return Err(LayoutError {
                        msg: format!(
                            "`else` goes under its `if`, at column {want} (here column {col}): `let x =` / `if c:` on its own line, or `let x = if c:` with `else:` under the `if`; `hrs fmt` moves it"
                        ),
                        span: e.span,
                    });
                }
            }
        }
        if toks.iter().any(|t| !t.is_comment()) {
            prev_opens_if = opens_if(toks);
            prev_header = Some(toks);
        }
        if let Node::Block(b) = n {
            check_else(&b.body)?;
            // A block's tail may open a block of its own -- `)` then `(` then
            // `if c:`, a second isolated `if` argument after a first -- and an
            // `else` after it belongs to that `if` (2026-09-25; the emitter
            // writes it as the call's next argument, `continues_args`).
            if let Some(last) = b.tail.last() {
                check_else(&b.tail)?;
                let last_toks = match last {
                    Node::Line(l) => Some(&l.toks),
                    Node::Block(t) => Some(&t.header.toks),
                    Node::Group(_) => None,
                };
                if let Some(t) = last_toks.filter(|t| t.iter().any(|x| !x.is_comment())) {
                    prev_opens_if = opens_if(t);
                    prev_header = Some(t);
                }
            }
        }
    }
    Ok(())
}

/// Reject Rust call syntax written into a macro invocation.
fn check_juxt(nodes: &[Node], kind: BlockKind) -> Result<(), LayoutError> {
    let stmt = matches!(kind, BlockKind::Stmts | BlockKind::Arms | BlockKind::Macro | BlockKind::Rep);
    for n in nodes {
        match n {
            Node::Line(l) => {
                if let Err(e) = crate::juxt::check(&l.toks, stmt, false) {
                    return Err(LayoutError { msg: e.msg, span: e.span });
                }
            }
            // A matcher is not an expression; the arm's body is checked.
            Node::Block(b) if kind == BlockKind::MacroRules => check_juxt(&b.body, b.kind)?,
            Node::Block(b) => {
                if let Err(e) = crate::juxt::check(&b.header.toks, stmt, true) {
                    return Err(LayoutError { msg: e.msg, span: e.span });
                }
                check_juxt(&b.body, b.kind)?;
            }
            Node::Group(g) => check_juxt(&g.body, g.kind)?,
        }
    }
    Ok(())
}

/// One parameter per group. `fn f (a: T, b: U)` is Rust's spelling of what
/// Harsh writes `fn f (a: T) (b: U)`, and one construct has one spelling.
fn check_fn_params(toks: &[Token]) -> Result<(), LayoutError> {
    check_bare_param(toks)?;
    let Some(groups) = crate::rules::fn_param_groups(toks) else { return Ok(()) };
    let n = groups.len();
    for (o, c) in groups {
        // A group holds a parameter, so an empty one holds nothing -- and a
        // function with no parameters is `fn name$`. The synthetic `()` that
        // `$` becomes is the only empty group allowed here.
        if c == o + 1 && toks[o].dollar && n > 1 {
            return Err(LayoutError {
                msg: "`$` means no parameters; a function with parameters lists its groups only".into(),
                span: toks[o].span,
            });
        }
        if c == o + 1 && !toks[o].synthetic {
            let name = toks[..o].iter().rev().find(|t| t.kind == Tk::Ident && t.text != "fn").map(|t| t.text.clone()).unwrap_or_default();
            return Err(LayoutError {
                msg: format!("`()` is the unit value; a function with no parameters is `fn {name}$`"),
                span: Span { lo: toks[o].span.lo, hi: toks[c].span.hi },
            });
        }
        if let Some(&i) = crate::rules::param_list_commas(toks, o, c).first() {
            return Err(LayoutError {
                msg: "a parameter group holds one parameter; write `(a: T) (b: U)`, one group each".into(),
                span: toks[i].span,
            });
        }
    }
    Ok(())
}

/// A lone parameter may drop its parentheses; with more than one, every
/// parameter is a group. A bare parameter followed by a group -- `fn add &self
/// (k: i32)` -- used to emit `fn add(&self(k: i32))`, invalid Rust, silently.
fn check_bare_param(toks: &[Token]) -> Result<(), LayoutError> {
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    let Some(fpos) = sig.iter().position(|&i| toks[i].is_kw("fn")) else { return Ok(()) };
    let mut p = fpos + 1;
    if p >= sig.len() || toks[sig[p]].kind != Tk::Ident {
        return Ok(());
    }
    p += 1;
    // Skip generics.
    if p < sig.len() && toks[sig[p]].kind == Tk::Lt {
        let mut d = 0i32;
        while p < sig.len() {
            match toks[sig[p]].kind {
                Tk::Lt => d += 1,
                Tk::Gt => {
                    d -= 1;
                    if d == 0 {
                        p += 1;
                        break;
                    }
                }
                _ => {}
            }
            p += 1;
        }
    }
    // The paren form is checked by `fn_param_groups`; here only the bare one.
    if p >= sig.len() || toks[sig[p]].kind == Tk::Open('(') {
        return Ok(());
    }
    let start = sig[p];
    // The bare region ends at a top-level `->`, or at the block colon / `;`.
    let mut d = 0i32;
    let mut q = p;
    while q < sig.len() {
        let t = &toks[sig[q]];
        match t.kind {
            // `[where ..]` ends the parameter list; it is not a group of it.
            Tk::Open('[') if d == 0 && toks.get(sig[q] + 1).map_or(false, |n| n.is_kw("where")) => break,
            Tk::Open(_) => {
                // A top-level group inside a bare parameter is fine only when
                // it is part of the type or pattern: after `:`, after `fn`,
                // or opening a tuple pattern. After a name or `self` it is a
                // second parameter.
                if d == 0 && q > p {
                    let prev = &toks[sig[q - 1]];
                    let param_like = (prev.kind == Tk::Ident && !crate::rules::is_keyword(&prev.text) && prev.text != "fn")
                        || prev.is_kw("self");
                    if param_like && t.kind == Tk::Open('(') {
                        return Err(LayoutError {
                            msg: format!(
                                "one parameter may be bare; with more, every one is a group: `({}) {}`",
                                toks[start..sig[q]].iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ").replace("& ", "&").replace("&mut ", "&mut "),
                                toks[sig[q]].text
                            ),
                            span: t.span,
                        });
                    }
                }
                d += 1;
            }
            Tk::Close(_) => d -= 1,
            _ if d == 0 && (t.text == "->" || t.is_kw("where")) => break,
            Tk::Colon if d == 0 && q + 1 == sig.len() => break,
            Tk::Semi if d == 0 => break,
            _ => {}
        }
        q += 1;
    }
    Ok(())
}

/// `;` means "discard this block's tail value". A struct field, an enum
/// variant, a match arm and a use-tree entry are not blocks and have no tail,
/// so a trailing `;` there is meaningless -- and would collide with the `,`
/// this position inserts.
fn check_semis(nodes: &[Node], kind: BlockKind) -> Result<(), LayoutError> {
    let named = match kind {
        BlockKind::Fields => "a field or variant",
        BlockKind::Arms => "a match arm",
        BlockKind::MacroRules => "a macro arm",
        BlockKind::Lit => "a field",
        _ => "",
    };
    // Which node is the block's last statement: a `;` is legal only there.
    let last = nodes.iter().rposition(|n| {
        let toks = match n {
            Node::Line(l) => &l.toks,
            Node::Block(b) => &b.header.toks,
            Node::Group(_) => return true,
        };
        toks.iter().any(|t| !t.is_comment() && t.kind != Tk::Hash)
    });
    for (i, n) in nodes.iter().enumerate() {
        match n {
            Node::Group(g) => check_semis(&g.body, g.kind)?,
            Node::Line(l) => {
                let trailing = l.toks.iter().rev().find(|t| !t.is_comment());
                // A `;` means "emit one after the block's last statement". On
                // any earlier statement the newline already ends it, so the
                // `;` is redundant at best and a Rust habit at worst.
                if named.is_empty() && Some(i) != last {
                    if let Some(t) = trailing {
                        if t.kind == Tk::Semi {
                            return Err(LayoutError {
                                msg: "`;` is only written after a block's last statement; \
                                      a newline ends every other one"
                                    .into(),
                                span: t.span,
                            });
                        }
                    }
                }
                if !named.is_empty() {
                    if let Some(t) = trailing {
                        if t.kind == Tk::Semi {
                            return Err(LayoutError {
                                msg: format!("`;` is not valid at the end of {}", named),
                                span: t.span,
                            });
                        }
                        // The block inserts the commas Rust needs; a written
                        // one is a second spelling of the same thing, and
                        // would come out doubled.
                        if t.kind == Tk::Comma {
                            return Err(LayoutError {
                                msg: format!(
                                    "`,` is not written at the end of {}; the newline separates entries",
                                    named
                                ),
                                span: t.span,
                            });
                        }
                    }
                }
            }
            Node::Block(b) => check_semis(&b.body, b.kind)?,
        }
    }
    Ok(())
}

/// The columns an `else` may take to answer the block whose header is
/// `toks`: where each of the header's physical lines begins (the old
/// placement, read as a compromise), and the column of each `if` in it --
/// `else:` under its `if`, the user's rule (2026-11-29): `let x = if c:` /
/// `else:` under the `if`, `(if c:` / ` else:` one column past the `(`.
fn header_cols(toks: &[Token]) -> Vec<usize> {
    let mut cols: Vec<usize> = toks.iter().filter_map(|t| t.line_start).collect();
    for (k, t) in toks.iter().enumerate() {
        if !t.is_kw("if") {
            continue;
        }
        // The token that starts this physical line gives the column.
        if let Some(first) = toks[..=k].iter().rev().find(|x| x.line == t.line && x.line_start.is_some()) {
            let col = first.line_start.unwrap_or(0) + (t.span.lo - first.span.lo) as usize;
            cols.push(col);
        }
    }
    cols
}

fn build_block(lines: &[Line], idx: &mut usize, min_indent: usize, outer: BlockKind, open: &mut Vec<usize>) -> Result<Vec<Node>, LayoutError> {
    let mut out = Vec::new();
    open.push(min_indent);
    // The column of the nested block that closed most recently, for the
    // message: a misaligned line usually meant to be in that one.
    let mut closed: Option<usize> = None;
    // Where the physical lines of that block's header start: an `else` may
    // align with the `if` it answers even when the `if` is a continuation
    // line (`let d =` / `if c:` / ... / `else:` under the `if`).
    let mut closed_header_cols: Vec<usize> = Vec::new();
    while *idx < lines.len() {
        let ln = &lines[*idx];
        if ln.indent < min_indent {
            break;
        }
        // A line deeper than this block's column but not a continuation
        // (those were merged already) has dedented from a nested block to a
        // column no block uses. It can only be a typo, and reading it as a
        // statement of this block would move it between scopes silently.
        let is_else = ln.toks.iter().find(|t| !t.is_comment()).map_or(false, |t| t.kind == Tk::Ident && t.text == "else");
        if ln.indent > min_indent && !ln.tail_of_block && !(is_else && closed_header_cols.contains(&ln.indent)) {
            let cols: Vec<String> = open.iter().map(|c| c.to_string()).collect();
            let sp = ln.toks.first().map(|t| t.span).unwrap_or(Span::new(0, 0));
            open.pop();
            let above = closed.map(|c| format!(" the block above is at column {},", c)).unwrap_or_default();
            return Err(LayoutError {
                msg: format!(
                    "column {} matches no open block;{} the enclosing block{} at column{} {}",
                    ln.indent,
                    above,
                    if cols.len() == 1 { " is" } else { "s are" },
                    if cols.len() == 1 { "" } else { "s" },
                    cols.join(", ")
                ),
                span: sp,
            });
        }
        *idx += 1;

        // The rest of a statement whose paren-block just closed: it belongs
        // to the block node emitted immediately before, not to a new line.
        if ln.tail_of_block {
            // A tail that ends in `:` -- `if xs <- any (|x|:` / body / `):`
            // -- opens the header's own block: the `if` body follows it.
            let tail_opens = opens_block(&ln.toks);
            if let Some(Node::Block(_)) = out.last() {
                let tail = match tail_opens {
                    Some(arrow) => {
                        let kind = classify(&ln.toks, outer);
                        let body_indent = lines.get(*idx).map(|l| l.indent).unwrap_or(0);
                        if *idx >= lines.len() || body_indent <= ln.indent {
                            let sp = last_significant(&ln.toks).map(|t| t.span).unwrap_or(Span::new(0, 0));
                            return Err(LayoutError { msg: "expected an indented block after this".into(), span: sp });
                        }
                        // The tail may open a markup or tree block as a
                        // header does: `) <- map (|line| view! do:`.
                        let body = build_block(lines, idx, body_indent, kind, open)?;
                        let block = Block { header: clone_line(ln), arrow_opener: arrow, kind, body, tail: Vec::new() };
                        closed = Some(body_indent);
                        closed_header_cols = header_cols(&ln.toks);
                        vec![Node::Block(block)]
                    }
                    None => expand_item(&ln.toks, 0, ln.toks.len(), outer, ln)?,
                };
                if let Some(Node::Block(b)) = out.last_mut() {
                    // The tail belongs to the innermost block still open at
                    // the end: a tail that opened its own block (`) <- map
                    // (|line| view! do:`) takes the next tail, not the
                    // block that tail closed first.
                    let target = innermost_tail_block(b);
                    target.tail = tail;
                }
                continue;
            }
        }

        // A declaration header opens its body by grammar -- when a deeper
        // line follows. Without one it is a unit or tuple struct, a line.
        // A record variant in an enum body opens the same way.
        let next_deeper = lines.get(*idx).map_or(false, |n| n.indent > ln.indent);
        let opens = match opens_block(&ln.toks) {
            Some(a) => {
                if decl_header(&ln.toks) && !next_deeper {
                    None
                } else {
                    Some(a)
                }
            }
            None if outer == BlockKind::Fields && variant_header(&ln.toks) && next_deeper => Some(false),
            None => None,
        };
        match opens {
            None => {
                check_old_inline_literal(ln, outer)?;
                {
                    let sig: Vec<&Token> = ln.toks.iter().filter(|t| !t.is_comment()).collect();
                    // A declaration's where clause stands on its header line,
                    // `struct W<T> [where T: Clone]`; on a line of its own
                    // beneath -- a function's multi-line form -- it was
                    // emitted as a field, `where T: Clone,`, invalid Rust
                    // (found 2026-09-24).
                    let where_line = outer == BlockKind::Fields
                        && sig.len() >= 3
                        && sig[0].kind == Tk::Open('[')
                        && sig[1].is_kw("where")
                        && sig[sig.len() - 1].kind == Tk::Close(']');
                    if where_line {
                        return Err(LayoutError {
                            msg: "a declaration's where clause stands on its header line: `struct W<T> [where T: Clone]` with the fields beneath".into(),
                            span: sig[0].span,
                        });
                    }
                    check_inline_old_marks(&sig)?;
                    check_backslash_head(&sig)?;
                    check_trailing_semi(&sig, outer)?;
                    check_closure_params(&sig)?;
                    check_inline_if_block_else(&sig)?;
                    check_arrow_spacing(&sig)?;
                }
                // A `fn` with its body on the same line is checked as one
                // with the body beneath: `fn f (a: i32, b: i32) -> i32: a`
                // was accepted and written as Rust's comma list (found
                // writing the developer book, 0.7.3).
                if inline_colon(&ln.toks, 0, ln.toks.len(), outer).is_some() {
                    check_fn_params(&ln.toks)?;
                }
                if inline_colon(&ln.toks, 0, ln.toks.len(), outer).is_some() {
                    let mut nodes = expand_item(&ln.toks, 0, ln.toks.len(), outer, ln)?;
                    if let Some(Node::Block(b)) = nodes.first_mut() {
                        b.header.comments = ln.comments.clone();
                        b.header.blank_before = ln.blank_before;
                    }
                    out.extend(nodes);
                } else {
                    // `$( .. )*` alone on its line is a repetition of
                    // whatever the block holds -- statements, arms, fields.
                    if let Some(g) = repetition(ln, outer)? {
                        out.push(Node::Group(g));
                        continue;
                    }
                    if outer == BlockKind::MacroRules {
                        check_macro_arm(&ln.toks)?;
                    }
                    check_fn_params(&ln.toks)?;
                    out.push(Node::Line(clone_line(ln)))
                }
            }
            Some(arrow) => {
                // `use a.b:` with entries below never produced valid Rust and
                // would be a second spelling of the paren tree. One spelling.
                if ln.toks.iter().find(|t| !t.is_comment()).map_or(false, |t| t.kind == Tk::Ident && t.text == "use") {
                    return Err(LayoutError {
                        msg: "`use` does not open a block; group imports in parentheses, `use a.b.(C, D)`".into(),
                        span: last_significant(&ln.toks).map(|t| t.span).unwrap_or(Span::new(0, 0)),
                    });
                }
                check_fn_params(&ln.toks)?;
                check_old_marks(ln, outer)?;
                let kind = classify(&ln.toks, outer);
                let body_indent = lines.get(*idx).map(|l| l.indent).unwrap_or(0);
                if *idx >= lines.len() || body_indent <= ln.indent {
                    let sp = last_significant(&ln.toks).map(|t| t.span).unwrap_or(Span::new(0, 0));
                    return Err(LayoutError {
                        msg: "expected an indented block after this".into(),
                        span: sp,
                    });
                }
                let body = build_block(lines, idx, body_indent, kind, open)?;
                closed = Some(body_indent);
                closed_header_cols = header_cols(&ln.toks);
                out.push(Node::Block(Block {
                    header: clone_line(ln),
                    arrow_opener: arrow,
                    kind,
                    body,
                    tail: Vec::new(),
                }));
            }
        }
    }
    open.pop();
    Ok(out)
}

/// The block a new tail attaches to: the last block, or the block its
/// own tail ends with, and so on down.
fn innermost_tail_block(b: &mut Block) -> &mut Block {
    // Walk the chain of tail blocks iteratively: the borrow checker will
    // not let a recursive `&mut` return borrow `b` twice.
    let mut cur: &mut Block = b;
    loop {
        let has_block = matches!(cur.tail.last(), Some(Node::Block(_)));
        if !has_block {
            return cur;
        }
        match cur.tail.last_mut() {
            Some(Node::Block(inner)) => cur = inner,
            _ => unreachable!(),
        }
    }
}

/// Lay out a delimited fragment -- the tokens strictly inside a hole or a
/// repetition -- on its own. The first token takes the column of the line
/// holding the opener as its own, so the body indents past that line and the
/// closer returns to it: the paren-block shape, applied to `{` and `$(`.
fn fragment(toks: &[Token], opener_line_indent: usize, kind: BlockKind) -> Result<Vec<Node>, LayoutError> {
    let mut v = toks.to_vec();
    if v.is_empty() {
        return Ok(Vec::new());
    }
    if v[0].line_start.is_none() {
        v[0].line_start = Some(opener_line_indent);
    }
    let base_line = v[0].line.saturating_sub(1);
    let lines = logical_lines(physical_lines_from(v, base_line));
    check_braces(&lines)?;
    check_group_lines(&lines)?;
    check_continuations(&lines)?;
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    let min = lines[0].indent;
    let mut idx = 0usize;
    let nodes = build_block(&lines, &mut idx, min, kind, &mut Vec::new())?;
    if idx < lines.len() {
        let sp = lines[idx].toks.first().map(|t| t.span).unwrap_or(Span::new(0, 0));
        return Err(LayoutError {
            msg: format!(
                "column {} is left of the fragment's first line at column {}; its lines indent past the line that opens it",
                lines[idx].indent, min
            ),
            span: sp,
        });
    }
    Ok(nodes)
}

/// The index of the bracket closing the one opened at `i`.
fn matching_close(toks: &[Token], i: usize) -> Option<usize> {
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

/// A repetition that is the whole of its line, `$( .. )*`, in a macro body
/// (rule 2): it holds what its block holds -- statements, each of which
/// takes `;`; arms or fields, each with its `,`. A multi-line one has `$(`
/// line-final, the body beneath, `)*` as its own line.
fn repetition(ln: &Line, outer: BlockKind) -> Result<Option<Group>, LayoutError> {
    let toks = &ln.toks;
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    if sig.len() < 3
        || toks[sig[0]].kind != Tk::Punct
        || toks[sig[0]].text != "$"
        || toks[sig[0]].synthetic
        || toks[sig[1]].kind != Tk::Open('(')
        || toks[sig[1]].span.lo != toks[sig[0]].span.hi
    {
        return Ok(None);
    }
    let Some(c) = matching_close(toks, sig[1]) else { return Ok(None) };
    let after: Vec<usize> = sig.iter().copied().filter(|&i| i > c).collect();
    let is_op = |i: usize| toks[i].kind == Tk::Punct && matches!(toks[i].text.as_str(), "*" | "+" | "?");
    match after.as_slice() {
        [] => {}
        [op] if is_op(*op) => {}
        [sep, op] if is_op(*op) => {
            return Err(LayoutError {
                msg: format!(
                    "a repetition takes no separator in Harsh; its statements take `;` and its expressions `,` from the layout, so write `)`{}",
                    toks[*op].text
                ),
                span: toks[*sep].span,
            });
        }
        // Something follows the repetition: it is part of an expression, not
        // a statement of its own.
        _ => return Ok(None),
    }
    if c == sig[1] + 1 {
        return Err(LayoutError { msg: "an empty repetition".into(), span: toks[sig[1]].span });
    }
    let kind = match outer {
        BlockKind::Stmts | BlockKind::Macro | BlockKind::Rep => BlockKind::Rep,
        k => k,
    };
    let body_own_line = toks[sig[1] + 1].line_start.is_some();
    let body = fragment(&toks[(sig[1] + 1)..c], ln.indent, kind)?;
    Ok(Some(Group {
        open: vec![toks[sig[0]].clone(), toks[sig[1]].clone()],
        body,
        close: toks[c..].to_vec(),
        kind,
        body_own_line,
    }))
}

/// A one-line arm of a `macro_rules!` body must be `( matcher ) => group`,
/// the transcriber a bracketed group of Rust's. The Harsh spelling of a
/// transcriber is the block, `=> do:`.
fn check_macro_arm(toks: &[Token]) -> Result<(), LayoutError> {
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    let Some(first) = sig.first() else { return Ok(()) };
    if toks[*first].kind == Tk::Hash {
        return Ok(());
    }
    let mut d = 0i32;
    let mut arrow = None;
    for &i in &sig {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::FatArrow if d == 0 => {
                arrow = Some(i);
                break;
            }
            _ => {}
        }
    }
    let Some(arrow) = arrow else {
        return Err(LayoutError {
            msg: "expected a macro arm, `( matcher ) => do:`".into(),
            span: toks[*first].span,
        });
    };
    let mut rest: Vec<usize> = sig.iter().copied().filter(|&i| i > arrow).collect();
    // A written `;` or `,` is `check_semis`'s to reject, by name.
    if rest.last().map_or(false, |&i| matches!(toks[i].kind, Tk::Semi | Tk::Comma)) {
        rest.pop();
    }
    let group = match rest.first() {
        Some(&o) if matches!(toks[o].kind, Tk::Open(_)) => matching_close(toks, o).map(|c| (o, c)),
        _ => None,
    };
    let ok = matches!(group, Some((_, c)) if rest.last() == Some(&c));
    if !ok {
        let at = rest.first().copied().unwrap_or(arrow);
        return Err(LayoutError {
            msg: "a macro arm's transcriber is a block: `=> do:` with the body beneath, `=> do: expr` on one line, or Rust's `=> { .. }`".into(),
            span: toks[at].span,
        });
    }
    Ok(())
}

fn clone_line(l: &Line) -> Line {
    Line {
        toks: l.toks.clone(),
        comments: l.comments.clone(),
        blank_before: l.blank_before,
        indent: l.indent,
        tail_of_block: l.tail_of_block,
    }
}

/// Does `t` end an operand, so that a `|` after it is bit-or?
fn closes_operand(t: &Token) -> bool {
    match t.kind {
        Tk::Ident => !crate::rules::is_keyword(&t.text) || matches!(t.text.as_str(), "self" | "Self"),
        Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::TupleIdx | Tk::Close(_) => true,
        Tk::Punct => t.text == "?" || t.text == "$",
        _ => false,
    }
}
