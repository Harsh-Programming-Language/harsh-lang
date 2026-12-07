// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Juxtaposed application.
//!
//! `f a b` is a call with two arguments. Parentheses isolate a single argument
//! and never group several, so `(a, b)` is always a tuple.
//!
//! The whole difficulty is knowing where expressions are. Adjacent identifiers
//! mean application in expression position, but something else entirely in a
//! type (`&mut Formatter`), a pattern (`Some(d)`), or a declaration
//! (`let mut sum`). So rather than transform everywhere and carve out
//! exceptions, this pass computes the expression regions of a line and works
//! only inside them.

use crate::lex::{Span, Tk, Token};

#[derive(Debug)]
pub struct JuxtError {
    pub msg: String,
    pub span: Span,
}

/// What to do at a given token index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Jx {
    /// Write `(` before this token.
    Open,
    /// Write `, ` before this token.
    Comma,
    /// Write `)` after this token.
    Close,
    /// Drop this token: an isolating paren whose job the argument list now does.
    Drop,
    /// Close the argument list *after* the block that follows, because the last
    /// argument is a closure whose body is that block.
    CloseAfterBlock,
}

/// Keywords that cannot begin an application, because they introduce
/// something else.
pub const NOT_CALLABLE: [&str; 33] = [
    "let", "mut", "ref", "if", "else", "while", "for", "in", "loop", "match", "return", "break",
    "continue", "as", "where", "impl", "dyn", "move", "unsafe", "async", "await", "fn", "pub",
    "do", "const", "static", "type", "struct", "enum", "trait", "mod", "use", "extern",
];

/// A closure parameter list: `|a, b|`, or `||` for none.
fn closure_params_end(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    // `async:` and `async move:` head a block the way a closure's parameters
    // do, so `spawn async:` with the body beneath is `spawn(async { … })`.
    // Only when the head ends the region -- an `async fn` is not this.
    if i < end && toks[i].is_kw("async") {
        let k = if i + 1 < end && toks[i + 1].is_kw("move") { i + 2 } else { i + 1 };
        return if k >= end { Some(k) } else { None };
    }
    // `move |x|` and `move ||`: the keyword is part of the closure's head.
    if i + 1 < end && toks[i].is_kw("move") {
        return closure_params_end(toks, i + 1, end);
    }
    if i >= end || toks[i].kind != Tk::Punct {
        return None;
    }
    if toks[i].text == "||" {
        return Some(i + 1);
    }
    if toks[i].text != "|" {
        return None;
    }
    let mut k = i + 1;
    let mut d = 0i32;
    while k < end {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Punct if d == 0 && toks[k].text == "|" => return Some(k + 1),
            Tk::Semi => return None,
            _ => {}
        }
        k += 1;
    }
    None
}

fn is_atom_start(toks: &[Token], i: usize, end: usize) -> bool {
    let t = &toks[i];
    match t.kind {
        Tk::Ident => !NOT_CALLABLE.contains(&t.text.as_str()),
        Tk::Int | Tk::Float | Tk::Str | Tk::Char => true,
        Tk::Open('(') => true,
        // `$x` -- a macro metavariable -- and `$( .. )*`, a repetition, are
        // atoms in a transcriber. A `$` that reaches this pass is always one
        // of those: the apply-to-nothing suffix became `()` before it.
        Tk::Punct if t.text == "$" && !t.synthetic => metavar_end(toks, i, end).is_some(),
        _ => false,
    }
}

/// Index just past a metavariable `$x` or a repetition `$( .. )*` starting at
/// `i`. The sigil is tight against what follows; `$( .. )` may take one
/// repetition operator, `*`, `+` or `?`.
fn metavar_end(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    if i + 1 >= end || toks[i].text != "$" || toks[i].kind != Tk::Punct || toks[i + 1].span.lo != toks[i].span.hi {
        return None;
    }
    match toks[i + 1].kind {
        Tk::Ident => Some(i + 2),
        Tk::Open('(') => {
            let mut d = 0i32;
            let mut k = i + 1;
            while k < end {
                match toks[k].kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => {
                        d -= 1;
                        if d == 0 {
                            let op = k + 1 < end
                                && toks[k + 1].kind == Tk::Punct
                                && matches!(toks[k + 1].text.as_str(), "*" | "+" | "?");
                            return Some(if op { k + 2 } else { k + 1 });
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            None
        }
        _ => None,
    }
}

/// Index just past a macro's brace body starting at `i`: `m! { .. }`, with
/// the bang immediately before the brace, or `macro_rules! name { .. }`.
/// (A brace body is Harsh like any other brace -- the earlier rule that
/// nothing inside juxtaposes was withdrawn -- so this is kept for callers
/// that need the body's extent.)
#[allow(dead_code)]
pub fn macro_brace_end(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    if i >= end || toks[i].kind != Tk::Open('{') || i == 0 {
        return None;
    }
    let bang = |k: usize| toks[k].kind == Tk::Punct && toks[k].text == "!" && k > 0 && toks[k - 1].kind == Tk::Ident;
    let is_macro = bang(i - 1) || (i >= 3 && toks[i - 1].kind == Tk::Ident && bang(i - 2) && toks[i - 3].is_kw("macro_rules"));
    if !is_macro {
        return None;
    }
    let mut d = 0i32;
    let mut k = i;
    while k < end {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                d -= 1;
                if d == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// Index just past the atom starting at `i`, or None.
///
/// An atom is an identifier (optionally a path `a.b.c`, optionally with
/// generics, optionally a macro `name!`), a literal, or a parenthesised group.
/// A range is never an atom (since 0.12.0; from 0.2 to 0.11 a range of
/// atoms was one): by Rust's precedence it binds last, so a range argument
/// is isolated, `f (0..3)`, and nothing here extends an atom over `..`.
fn atom_end(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    // Rust's precedence carries over (the user's ruling, 2026-12-02): a range
    // is never an atom. `take 0..3` is `take(0)..3` by precedence, and since
    // its spacing says otherwise it is refused (`check_spacing`); a range
    // argument is isolated, `take (0..3)`.
    //
    // A prefix written tight against its atom, with a space before it, starts
    // an argument (2026-12-02): `fun &x &b c &d`, `f -1`, `f *c`, `f !ok`,
    // `f &mut x`, `f &&x`. It takes the one atom after it, with that atom's
    // own postfixes (`&v[0]`, `&t.0`). Written tight before -- `a-b` -- or
    // spaced after -- `a - b`, `a & b` -- it is the binary operator.
    if let Some(e) = prefixed_atom_end(toks, i, end) {
        return Some(e);
    }
    atom_end_base(toks, i, end)
}

/// Does a prefixed argument -- `&x`, `-1`, `&mut v` -- start at `i`?
pub fn is_prefixed_arg(toks: &[Token], i: usize) -> bool {
    prefixed_atom_end(toks, i, toks.len()).is_some()
}

/// A prefix operator, `&`, `&&`, `-`, `*` or `!`.
fn is_prefix_op(t: &Token) -> bool {
    t.kind == Tk::Punct && matches!(t.text.as_str(), "&" | "&&" | "-" | "*" | "!") && !t.synthetic
}

/// `&x`, `&mut x`, `&&x`, `-1`, `*c`, `!ok` starting at `i`: the prefix with
/// a space before it (or nothing: the region's start), tight against the
/// atom it takes. Returns the end of that atom.
fn prefixed_atom_end(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    if i >= end || !is_prefix_op(&toks[i]) {
        return None;
    }
    // Tight against what precedes it -- or after a token a rewrite made,
    // `.*`'s `hrs_std::DOT` -- it is the binary operator. (The `()` of `f$`
    // stands where the `$` stood: its spacing is the source's.)
    if i > 0 && ((toks[i - 1].span.hi == toks[i].span.lo && !toks[i - 1].synthetic) || (toks[i - 1].synthetic && !toks[i - 1].dollar)) {
        return None;
    }
    let mut j = i;
    // Prefixes may stack, each tight against the next: `&-x`, `!*p`.
    while j < end && is_prefix_op(&toks[j]) {
        if j + 1 >= end || toks[j + 1].span.lo != toks[j].span.hi {
            return None;
        }
        j += 1;
    }
    if toks[j - 1].text == "&" && toks[j].is_kw("mut") {
        j += 1;
        if j >= end {
            return None;
        }
    }
    atom_end_base(toks, j, end)
}

fn atom_end_base(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    // A closure is an argument atom only where it is unambiguous: when its
    // parameter list ends the region, as in a block header `map |n|:`. A
    // bitwise or cannot be followed by the block colon, so nothing else can
    // match. Anywhere else `|` and `||` stay operators -- `a || b` and
    // `"struct" | "enum"` must not be read as closures.
    if let Some(p) = closure_params_end(toks, i, end) {
        return if p >= end { Some(p) } else { None };
    }
    if i >= end || !is_atom_start(toks, i, end) {
        return None;
    }
    let mut k = i;
    match toks[k].kind {
        Tk::Punct => metavar_end(toks, i, end),
        Tk::Open('(') => {
            let mut d = 0i32;
            while k < end {
                match toks[k].kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => {
                        d -= 1;
                        if d == 0 {
                            return Some(dollar_end(toks, suffix_end(toks, k + 1, end), end));
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            None
        }
        Tk::Ident => {
            k += 1;
            // Path segments: `a.b.c`, and Harsh's turbofish `.<T>` as one more
            // step -- `parse_kv.<String> "x"` applies; until 2026-09-22 the
            // atom ended before the `.<` and the argument was left behind
            // (C1 of the edge sheet).
            loop {
                if k + 1 < end && toks[k].kind == Tk::Dot && toks[k + 1].kind == Tk::Ident {
                    k += 2;
                    continue;
                }
                if k + 1 < end && toks[k].kind == Tk::Dot && toks[k + 1].kind == Tk::Lt {
                    let mut d = 0i32;
                    let mut j = k + 1;
                    let mut closed = None;
                    while j < end {
                        match toks[j].kind {
                            Tk::Lt => d += 1,
                            Tk::Gt => d -= 1,
                            Tk::Punct if toks[j].text == ">>" => d -= 2,
                            Tk::Semi | Tk::Open('{') => break,
                            _ => {}
                        }
                        if d <= 0 {
                            if d == 0 {
                                closed = Some(j);
                            }
                            break;
                        }
                        j += 1;
                    }
                    if let Some(j) = closed {
                        k = j + 1;
                        continue;
                    }
                }
                break;
            }
            // No guess about a `<` (the user's rule, 2026-10-04): in an
            // expression only `.<` opens a generic list, extending the atom
            // in the loop above; a plain `<` is mapped as written, and rustc
            // judges. (A block here extended the atom over `Vec<i32>` when a
            // call or a path step followed its `>` -- the old turbofish.)
            // Macro bang. A macro is not a value, so nothing after its bang
            // indexes it: a bracket there, tight or spaced, is its first
            // argument, an array literal -- `vec! [1, 2]` is `vec!([1, 2])`
            // (ruled 2026-09-22, A1). The head ends at the bang.
            if k < end && toks[k].text == "!" && toks[k].span.lo == toks[k - 1].span.hi {
                return Some(dollar_end(toks, k + 1, end));
            }
            // Tuple indexes: `t.0`, `t.0.1`. A path segment can never start
            // with a digit, so `.0` after a name is always an index and is
            // part of the atom -- `show t.0 t.1` is two arguments.
            Some(dollar_end(toks, suffix_end(toks, k, end), end))
        }
        _ => Some(k + 1),
    }
}

/// Tokens shown as the source wrote them: its own spaces, and `f$` as `f$`.
fn show_source(toks: &[Token]) -> String {
    let mut out = String::new();
    let mut prev_hi: Option<u32> = None;
    for t in toks {
        if t.dollar {
            if matches!(t.kind, Tk::Open(_)) {
                out.push('$');
            }
            prev_hi = Some(t.span.hi);
            continue;
        }
        if let Some(h) = prev_hi {
            if t.span.lo > h {
                out.push(' ');
            }
        }
        out.push_str(&t.text);
        prev_hi = Some(t.span.hi);
    }
    out
}

/// Past an atom's tight suffixes: tuple indexes and tight indexes, in any
/// order -- `t.0`, `v[0].1`, `(f s).0`, `(f s)[i].1`. A group's suffix is
/// part of the group's atom as a name's is (parentheses only group, the
/// user's ruling, 2026-12-01).
fn suffix_end(toks: &[Token], mut k: usize, end: usize) -> usize {
    loop {
        let start = k;
        while k < end && toks[k].kind == Tk::TupleIdx {
            k += 1;
        }
        k = tight_index_end(toks, k, end);
        if k == start {
            return k;
        }
    }
}

/// The interiors of the `[..]` groups an atom carries are expression regions
/// of their own: `src[start..off <- min end]` applies `min` inside the index.
fn bracket_interiors(toks: &[Token], a: usize, b: usize, out: &mut Vec<(usize, Jx)>) {
    // Only the atom's own brackets: one inside a parenthesised group is
    // reached when that group is split, and must not be applied twice.
    let mut i = a;
    let mut depth = 0i32;
    while i < b {
        match toks[i].kind {
            Tk::Open('[') if depth == 0 => {
                if let Some(c) = matching_close_idx(toks, i, b) {
                    split_group(toks, i + 1, c, out);
                    i = c + 1;
                    continue;
                }
            }
            Tk::Open(_) => depth += 1,
            Tk::Close(_) => depth -= 1,
            _ => {}
        }
        i += 1;
    }
}

/// The groups after a range's `..` in an atom are expression regions of
/// their own: `..(split n)`, `0..(split n)` and `..=(split n)` apply `split`
/// (H14, Docreview 2026-10-12: only a group that starts the atom was
/// applied, so these came out `..(split n)`, Rust that does not parse).
fn range_groups(toks: &[Token], a: usize, b: usize, out: &mut Vec<(usize, Jx)>) {
    let mut i = a;
    let mut depth = 0i32;
    while i < b {
        match toks[i].kind {
            Tk::Open('(') if depth == 0 && i > a && toks[i - 1].kind == Tk::DotDot => {
                if let Some(c) = matching_close_idx(toks, i, b) {
                    split_group(toks, i + 1, c, out);
                    i = c + 1;
                    continue;
                }
            }
            Tk::Open(_) => depth += 1,
            Tk::Close(_) => depth -= 1,
            _ => {}
        }
        i += 1;
    }
}

/// A `[..]` written tight against what precedes it is an index and part of
/// the atom: `f arr[1]` is `f(arr[1])`, as `t.0` is part of `t`. Written with
/// a space it is an index too (brackets never apply), but inside an
/// application that spelling is refused rather than read either way -- see
/// `check`. The user's rule, 2026-09-11.
fn tight_index_end(toks: &[Token], mut k: usize, end: usize) -> usize {
    loop {
        if k < end
            && k > 0
            && toks[k].kind == Tk::Open('[')
            && toks[k].span.lo == toks[k - 1].span.hi
        {
            if let Some(c) = matching_close_idx(toks, k, end) {
                k = c + 1;
                while k < end && toks[k].kind == Tk::TupleIdx {
                    k += 1;
                }
                continue;
            }
        }
        return k;
    }
}

/// The `<>` of `f<>`, written tight: `<` against what it marks, `>` against `<`.
pub fn is_each_mark(toks: &[Token], k: usize) -> bool {
    k >= 1
        && k + 1 < toks.len()
        && toks[k].kind == Tk::Lt
        && toks[k + 1].kind == Tk::Gt
        && toks[k].span.hi == toks[k + 1].span.lo
        && toks[k - 1].span.hi == toks[k].span.lo
        && match toks[k - 1].kind {
            Tk::Ident => !crate::rules::is_keyword(&toks[k - 1].text),
            Tk::Close(')') => true,
            _ => false,
        }
}

/// `f<>` -- apply to each. Until `rewrite_each` runs, after the pipes, the
/// mark belongs to the atom it follows, as `$` does: `a |> f64.sqrt<>` pipes
/// into `f64.sqrt<>`, one function.
fn each_end(toks: &[Token], k: usize, end: usize) -> usize {
    if k + 1 < end && is_each_mark(toks, k) { k + 2 } else { k }
}

/// `f$` -- apply to nothing. `rewrite_dollar` has already turned the `$` into
/// a synthetic `()`, and that pair belongs to the atom it follows: `f$` is one
/// atom, `f()`, wherever it stands, so `g f$ 5` is `g(f(), 5)` and `f$ |> g`
/// is `g(f())`. A *source* `()` is never absorbed: it is a group holding the
/// unit value, and `f ()` is `f(())`.
fn dollar_end(toks: &[Token], k: usize, end: usize) -> usize {
    let k = each_end(toks, k, end);
    if k + 1 < end
        && toks[k].dollar
        && toks[k].kind == Tk::Open('(')
        && toks[k + 1].dollar
        && toks[k + 1].kind == Tk::Close(')')
    {
        k + 2
    } else {
        k
    }
}

/// `a[i, j]` -- an index of several axes, as Julia writes it (ruled
/// 2026-09-21). Rust's `Index` takes one value, so the axes are a tuple:
/// `a[1, 2]` is `a[(1, 2)]`, `&a[0..2, ..]` is `&a[(0..2, ..)]`. One brick: *a
/// top-level comma in an index makes a tuple.* What the tuple selects is the
/// indexed type's business -- for `hrs_std`'s matrices an element, or a view.
///
/// A bracket indexes when it follows a value -- a name, `)`, `]`, `.0` --
/// spaced or not, which is the language's rule already. `[where T: A, U: B]`
/// follows a type and is not an index.
pub fn rewrite_comma_index(toks: &[Token]) -> Vec<Token> {
    if toks.iter().any(|t| t.is_kw("macro_rules")) || !toks.iter().any(|t| t.kind == Tk::Comma) {
        return toks.to_vec();
    }
    // Token index -> the paren to write before it.
    let mut before: std::collections::HashMap<usize, Tk> = std::collections::HashMap::new();
    for k in 1..toks.len() {
        let follows_value = match toks[k - 1].kind {
            Tk::Ident => !crate::rules::is_keyword(&toks[k - 1].text),
            Tk::Close(')') | Tk::Close(']') | Tk::TupleIdx => true,
            _ => false,
        };
        let indexes = toks[k].kind == Tk::Open('[')
            && follows_value
            && !toks.get(k + 1).map_or(false, |t| t.is_kw("where"));
        if !indexes {
            continue;
        }
        let (mut d, mut comma, mut close) = (0i32, false, None);
        for j in k..toks.len() {
            match toks[j].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if d == 0 {
                        close = Some(j);
                        break;
                    }
                }
                Tk::Comma if d == 1 => comma = true,
                _ => {}
            }
        }
        if let (true, Some(c)) = (comma, close) {
            before.insert(k + 1, Tk::Open('('));
            before.insert(c, Tk::Close(')'));
        }
    }
    if before.is_empty() {
        return toks.to_vec();
    }
    let mut v = Vec::with_capacity(toks.len() + before.len());
    for (k, t) in toks.iter().enumerate() {
        // `a[]`-with-a-comma cannot be: `k + 1 == c` needs an empty bracket.
        if let Some(kind) = before.get(&k) {
            let open = *kind == Tk::Open('(');
            let at = if open { toks[k - 1].span.hi } else { t.span.lo };
            v.push(Token {
                ctx: t.ctx,
                kind: kind.clone(),
                span: Span { lo: at, hi: at },
                text: if open { "(" } else { ")" }.to_string(),
                line_start: None,
                line: t.line,
                synthetic: true,
                dollar: false,
                tilde: false,
            });
        }
        v.push(t.clone());
    }
    v
}

/// A composition operator: `<<|` (mathematical order), `|>>` (pipeline
/// order), `•` (U+2022, typed with Option-8) and `∘` (U+2218, the ring
/// operator, the form a ligature font may draw) -- never the degree sign
/// `°` (the user, 2026-12-04).
fn compose_op(t: &Token) -> Option<&'static str> {
    if t.kind != Tk::Punct || t.synthetic {
        return None;
    }
    match t.text.as_str() {
        "<<|" | "∘" | "•" => Some("<<|"),
        "|>>" => Some("|>>"),
        _ => None,
    }
}

/// Which tokens stand inside a macro's brace body, `name! { .. }`: the DSL's
/// own text, which no Harsh rewrite touches (its holes are transpiled on
/// their own).
fn in_macro_body(toks: &[Token]) -> Vec<bool> {
    let mut mask = vec![false; toks.len()];
    let mut k = 0;
    while k < toks.len() {
        if toks[k].kind == Tk::Open('{') && k > 0 && toks[k - 1].kind == Tk::Punct && toks[k - 1].text == "!" {
            if let Some(c) = matching_close_idx(toks, k, toks.len()) {
                for m in mask.iter_mut().take(c).skip(k + 1) {
                    *m = true;
                }
                k = c + 1;
                continue;
            }
        }
        k += 1;
    }
    mask
}

fn compose_error(msg: &str, at: Span) -> JuxtError {
    JuxtError { msg: msg.to_string(), span: at }
}

/// Where the atom ending just before `k` starts: a group, or a name with its
/// path (`a.b.c`), or `f$`.
fn atom_start_before(toks: &[Token], k: usize) -> Option<usize> {
    let mut j = k.checked_sub(1)?;
    if toks[j].kind == Tk::Punct && toks[j].text == "$" {
        j = j.checked_sub(1)?;
    }
    match toks[j].kind {
        Tk::Close(_) => {
            let mut d = 0i32;
            loop {
                match toks[j].kind {
                    Tk::Close(_) => d += 1,
                    Tk::Open(_) => {
                        d -= 1;
                        if d == 0 {
                            return Some(j);
                        }
                    }
                    _ => {}
                }
                j = j.checked_sub(1)?;
            }
        }
        Tk::Ident => {
            while j >= 2 && toks[j - 1].kind == Tk::Dot && toks[j - 2].kind == Tk::Ident {
                j -= 2;
            }
            Some(j)
        }
        _ => None,
    }
}

/// Function composition (the user, 2026-12-04): `f <<| g` -- or `f • g`,
/// `f ∘ g` -- is f after g, `move |x| f(g(x))`, the mathematical order; `g |>> f` is
/// the same function in the pipes' order. Each operand is one atom, a chain
/// reads one way (`f <<| g <<| h` is `f(g(h(x)))`), and the result is one
/// atom: `xs <- map (f <<| g)`, `x |> (f <<| g)`. The pipes cannot compose:
/// `f |> g` passes `f` to `g`. The parameter is the first of `x`, `y`, `z`,
/// `v` no operand names. A macro's brace body is its DSL's and is skipped.
pub fn rewrite_compose(toks: &[Token]) -> Result<Vec<Token>, JuxtError> {
    if !toks.iter().any(|t| compose_op(t).is_some()) || toks.iter().any(|t| t.is_kw("macro_rules")) {
        return Ok(toks.to_vec());
    }
    let mut cur = toks.to_vec();
    loop {
        let body = in_macro_body(&cur);
        let Some(k) = (0..cur.len()).find(|&k| !body[k] && compose_op(&cur[k]).is_some()) else { break };
        let op = compose_op(&cur[k]).unwrap();
        let lo = atom_start_before(&cur, k)
            .ok_or_else(|| compose_error("a composition joins two functions, one atom on each side: `f <<| g`, `(5 |> add) <<| g`", cur[k].span))?;
        let mut atoms: Vec<(usize, usize)> = vec![(lo, k)];
        let mut at = k;
        loop {
            let end = atom_end(&cur, at + 1, cur.len())
                .ok_or_else(|| compose_error("a composition joins two functions, one atom on each side: `f <<| g`, `(5 |> add) <<| g`", cur[at].span))?;
            atoms.push((at + 1, end));
            match cur.get(end).and_then(compose_op) {
                Some(o) if o == op => at = end,
                Some(_) => return Err(compose_error("a composition reads one way: `<<|` (or `•`, `∘`) throughout, or `|>>` throughout; isolate one to mix them", cur[end].span)),
                None => break,
            }
        }
        let hi = atoms.last().unwrap().1;
        let names: Vec<&str> = cur[lo..hi].iter().filter(|t| t.kind == Tk::Ident).map(|t| t.text.as_str()).collect();
        let param = ["x", "y", "z", "v"].into_iter().find(|n| !names.contains(n)).unwrap_or("__hrs_x");
        // Outermost function first: f <<| g is f (g x); g |>> f is f (g x).
        let mut order: Vec<(usize, usize)> = atoms.clone();
        if op == "|>>" {
            order.reverse();
        }
        let t0 = cur[k].clone();
        let mk = |kind: Tk, text: &str, at: u32| Token {
            ctx: t0.ctx,
            kind,
            span: Span { lo: at, hi: at },
            text: text.to_string(),
            line_start: None,
            line: t0.line,
            synthetic: true,
            dollar: false,
            tilde: false,
        };
        let start = cur[lo].span.lo;
        // Parentheses only where the closure would otherwise reach too far:
        // not when it fills a group, a `let`'s value, an argument list's item.
        let before = if lo > 0 { Some(&cur[lo - 1]) } else { None };
        let after = cur.get(hi);
        let opens = before.map_or(true, |t| matches!(t.kind, Tk::Open(_) | Tk::Eq | Tk::Comma | Tk::FatArrow) || t.is_kw("return"));
        let closes = after.map_or(true, |t| matches!(t.kind, Tk::Close(_) | Tk::Comma | Tk::Semi));
        let wrap = !(opens && closes);
        let mut out: Vec<Token> = Vec::new();
        if wrap {
            out.push(mk(Tk::Open('('), "(", start));
        }
        out.extend([mk(Tk::Ident, "move", start), mk(Tk::Punct, "|", start), mk(Tk::Ident, param, start), mk(Tk::Punct, "|", start)]);
        out[0].line_start = cur[lo].line_start;
        for (n, &(a, b)) in order.iter().enumerate() {
            let mut f: Vec<Token> = cur[a..b].to_vec();
            // The operands are written as the source has them; their first
            // token is set apart from what the rewrite put before it.
            if let Some(first) = f.first_mut() {
                first.line_start = None;
            }
            out.extend(f);
            let at = cur[b - 1].span.hi + 1;
            out.push(mk(Tk::Open('('), "(", at));
            if n + 1 == order.len() {
                out.push(mk(Tk::Ident, param, at));
            }
        }
        for _ in 0..order.len() {
            out.push(mk(Tk::Close(')'), ")", cur[hi - 1].span.hi));
        }
        if wrap {
            out.push(mk(Tk::Close(')'), ")", cur[hi - 1].span.hi));
        }
        cur.splice(lo..hi, out);
    }
    Ok(cur)
}

/// The operators a section may hold, `||+ 1||` (the user, 2026-12-03).
fn is_section_op(t: &Token) -> bool {
    match t.kind {
        Tk::Lt | Tk::Gt => true,
        Tk::Punct => matches!(
            t.text.as_str(),
            "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "<=" | ">=" | "&&" | "&" | "^" | "<<" | ">>"
        ),
        _ => false,
    }
}

fn is_bars(t: &Token) -> bool {
    t.kind == Tk::Punct && t.text == "||" && !t.synthetic
}

/// An operator section (the user, 2026-12-03): `||+ 1||` is `|x| x + 1`,
/// `||10 -||` is `|x| 10 - x`. Parentheses only group, so a section has its
/// own bars. The opening `||` is spaced on its left and tight against the
/// operator (a right section) or the operand (a left section); the closing
/// `||` is the next one at the same depth, tight against what precedes it.
/// `|| -1` stays a closure that takes nothing: its bars are spaced and no
/// `||` closes it. The parameter is the first of `x`, `y`, `z`, `v` the
/// section does not name.
pub fn rewrite_sections(toks: &[Token]) -> Result<Vec<Token>, JuxtError> {
    if toks.iter().filter(|t| is_bars(t)).count() < 2 || toks.iter().any(|t| t.is_kw("macro_rules")) {
        return Ok(toks.to_vec());
    }
    let mut out: Vec<Token> = Vec::with_capacity(toks.len() + 8);
    let body = in_macro_body(toks);
    let mut i = 0usize;
    while i < toks.len() {
        let t = &toks[i];
        if body[i] {
            out.push(t.clone());
            i += 1;
            continue;
        }
        let spaced_left = i == 0 || toks[i - 1].span.hi < t.span.lo || matches!(toks[i - 1].kind, Tk::Open(_));
        let opens = is_bars(t) && spaced_left && i + 1 < toks.len() && toks[i + 1].span.lo == t.span.hi;
        if !opens {
            out.push(t.clone());
            i += 1;
            continue;
        }
        // The closing `||`: the next at this depth.
        let mut d = 0i32;
        let mut close = None;
        for j in (i + 1)..toks.len() {
            match toks[j].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => {
                    d -= 1;
                    if d < 0 {
                        break;
                    }
                }
                _ if d == 0 && is_bars(&toks[j]) => {
                    close = Some(j);
                    break;
                }
                _ => {}
            }
        }
        let Some(c) = close else {
            out.push(t.clone());
            i += 1;
            continue;
        };
        let inner = &toks[(i + 1)..c];
        let right = is_section_op(&inner[0]) && inner.len() > 1;
        let last = &inner[inner.len() - 1];
        let left = !right && inner.len() > 1 && is_section_op(last) && last.span.hi == toks[c].span.lo;
        if !right && !left {
            out.push(t.clone());
            i += 1;
            continue;
        }
        if toks[c - 1].span.hi != toks[c].span.lo {
            return Err(JuxtError {
                msg: "a section's closing `||` is tight against what precedes it, `||+ 1||`".to_string(),
                span: toks[c].span,
            });
        }
        let names: Vec<&str> = inner.iter().filter(|t| t.kind == Tk::Ident).map(|t| t.text.as_str()).collect();
        let param = ["x", "y", "z", "v"].into_iter().find(|n| !names.contains(n)).unwrap_or("__hrs_x");
        let mk = |kind: Tk, text: &str, at: u32| Token {
            ctx: t.ctx,
            kind,
            span: Span { lo: at, hi: at },
            text: text.to_string(),
            line_start: None,
            line: t.line,
            synthetic: true,
            dollar: false,
            tilde: false,
        };
        let lo = t.span.lo;
        out.push(mk(Tk::Open('('), "(", lo));
        out.push(mk(Tk::Punct, "|", lo));
        out.push(mk(Tk::Ident, param, lo));
        out.push(mk(Tk::Punct, "|", lo));
        if right {
            // The operand sits tight before the operator, so the spacing
            // check reads `x+ 1` as `x + 1` would be read.
            out.push(mk(Tk::Ident, param, inner[0].span.lo));
            out.extend(inner.iter().cloned());
        } else {
            let mut body: Vec<Token> = inner.to_vec();
            if let Some(f) = body.first_mut() {
                f.synthetic = true;
            }
            out.extend(body);
            out.push(mk(Tk::Ident, param, last.span.hi));
        }
        out.push(mk(Tk::Close(')'), ")", toks[c].span.hi));
        i = c + 1;
    }
    Ok(out)
}

/// A `use` declaration: `use a.b.*`, `pub use …`, `pub(crate) use …`. The one
/// place where `.*` is a glob and not an operator.
fn is_use_line(toks: &[Token]) -> bool {
    toks.iter().take(6).any(|t| t.is_kw("use"))
}

/// Julia's dotted operators: `a .* b`, `a .+ b`, `a .- b`, `a ./ b` -- the
/// operation applied element by element, shapes stretched as Julia stretches
/// them (ruled 2026-09-21).
///
/// A pure substitution, needing neither a type nor an expression parser:
/// `.*` becomes `* hrs_std.DOT *`. `a * DOT` is half an operation and `* b`
/// completes it; being two operators of one level, Rust's precedence and
/// associativity are already Julia's. `.` is otherwise the path separator,
/// which an operator can never follow -- except the glob of a `use`, so a
/// `use` declaration is left alone. Spacing does not matter: `a.*b` is the
/// same, as in Julia.
pub fn rewrite_dotted(toks: &[Token]) -> Vec<Token> {
    if is_use_line(toks) || toks.iter().any(|t| t.is_kw("macro_rules")) {
        return toks.to_vec();
    }
    let mut v: Vec<Token> = Vec::with_capacity(toks.len());
    for (i, t) in toks.iter().enumerate() {
        let op = toks.get(i + 1).filter(|n| {
            t.kind == Tk::Dot
                && n.kind == Tk::Punct
                && n.span.lo == t.span.hi
                && matches!(n.text.as_str(), "*" | "+" | "-" | "/")
        });
        let Some(op) = op else {
            v.push(t.clone());
            continue;
        };
        // The whole operator's span, so a diagnostic lands on `.*`.
        let span = Span { lo: t.span.lo, hi: op.span.hi };
        for (kind, text) in [
            (Tk::Punct, op.text.as_str()),
            (Tk::Ident, "hrs_std"),
            (Tk::Dot, "."),
            (Tk::Ident, "DOT"),
        ] {
            v.push(Token {
                ctx: t.ctx,
                kind,
                span,
                text: text.to_string(),
                line_start: None,
                line: t.line,
                synthetic: true,
                dollar: false,
                tilde: false,
            });
        }
        // The operator itself follows, untouched, and completes the pair.
    }
    v
}

/// `f<>` is *apply to each*: `f64.sqrt<> a`, `f64.powf<> a 2.0`,
/// `(|x| x * x)<> a`, `a |> f64.sqrt<>` -- Julia's `f.(a)` (the user's mark,
/// 2026-09-21). A suffix, tight like `$`, `!` and `~`, and like them it says
/// how the name is applied.
///
/// It becomes the head of a macro call, `hrs_std.each! f a b`, and the rest is
/// the ordinary application rule: the macro borrows every argument, because
/// applying a function to each element consumes nothing, and picks `each1` or
/// `each2` by their number. Runs after the pipes, which treat `f<>` as the one
/// function it is.
///
/// Rust's empty generic list (`f::<>(x)`, `P<>`) means nothing, so Harsh takes
/// the spelling and the converter drops Rust's -- the one place Harsh is not a
/// superset, recorded as such.
pub fn rewrite_each(toks: &[Token]) -> Result<Vec<Token>, JuxtError> {
    if toks.iter().any(|t| t.is_kw("macro_rules")) {
        return Ok(toks.to_vec());
    }
    let mut v: Vec<Token> = Vec::with_capacity(toks.len() + 4);
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let pair = t.kind == Tk::Lt
            && toks.get(i + 1).map_or(false, |n| n.kind == Tk::Gt && n.span.lo == t.span.hi);
        if !pair {
            v.push(t.clone());
            i += 1;
            continue;
        }
        if !is_each_mark(toks, i) {
            let name = i.checked_sub(1).map(|j| &toks[j]).filter(|p| p.kind == Tk::Ident).map(|p| p.text.clone()).unwrap_or_else(|| "f".into());
            return Err(JuxtError {
                msg: format!("`<>` applies a function to each element and is written tight against it: `{name}<> a`"),
                span: Span { lo: t.span.lo, hi: toks[i + 1].span.hi },
            });
        }
        // Where the marked function begins, in what has been written so far:
        // a parenthesised group, or a path `a.b.c`.
        let mut h = v.len() - 1;
        if v[h].kind == Tk::Close(')') {
            let mut d = 0i32;
            loop {
                match v[h].kind {
                    Tk::Close(_) => d += 1,
                    Tk::Open(_) => d -= 1,
                    _ => {}
                }
                if d == 0 || h == 0 {
                    break;
                }
                h -= 1;
            }
        } else {
            while h >= 2 && v[h - 1].kind == Tk::Dot && v[h - 2].kind == Tk::Ident {
                h -= 2;
            }
        }
        // Zero-width, and one short of the function: the inserted words are
        // tight among themselves (`each!`) but a space away from a marked
        // group, as `m! (..)` must be.
        let lo = v[h].span.lo.saturating_sub(1);
        let at = Span { lo, hi: lo };
        let head_starts_line = v[h].line_start.take();
        let mut head: Vec<Token> = Vec::with_capacity(4);
        for (kind, text) in [(Tk::Ident, "hrs_std"), (Tk::Dot, "."), (Tk::Ident, "each"), (Tk::Punct, "!")] {
            head.push(Token {
                ctx: t.ctx,
                kind,
                span: at,
                text: text.to_string(),
                line_start: None,
                line: t.line,
                synthetic: true,
                dollar: false,
                tilde: false,
            });
        }
        // If the function began its line, the inserted head begins it now.
        head[0].line_start = head_starts_line;
        v.splice(h..h, head);
        // The mark is gone from the tokens; its two characters now belong to
        // the function's last token, so they are not copied out as a gap and
        // a diagnostic on the function underlines `f<>`.
        if let Some(last) = v.last_mut() {
            last.span.hi = toks[i + 1].span.hi;
        }
        i += 2;
    }
    Ok(v)
}

/// `$` is *apply to nothing*: `main$`, `s <- len$`, `String.new$`, `m!$`,
/// `(add 10)$`, and `fn main$:` in a declaration. It is a suffix, tight like
/// the `!` of a macro, and it becomes a synthetic `()` before anything else
/// sees the line -- the pipes, the application rule and the parameter-group
/// rule then all handle it as the empty parenthesised group it stands for.
/// `()` written in source is therefore only ever the unit value.
///
/// A macro definition's transcriber uses `$` for metavariables; that line is
/// left untouched, as it is by the pipes.
pub fn rewrite_dollar(toks: &[Token]) -> Result<Vec<Token>, JuxtError> {
    if toks.iter().any(|t| t.is_kw("macro_rules")) {
        return Ok(toks.to_vec());
    }
    let mut v: Vec<Token> = Vec::with_capacity(toks.len() + 2);
    for (i, t) in toks.iter().enumerate() {
        // A `$` from a macro expansion is synthetic -- every spliced token is,
        // since its span points into the definition -- but it is still a call
        // marker and `f$` must still become `f()` (2026-09-18).
        if t.text != "$" || t.kind != Tk::Punct {
            v.push(t.clone());
            continue;
        }
        let prev = i.checked_sub(1).map(|j| &toks[j]);
        let after_name = prev.map_or(false, |p| {
            p.span.hi == t.span.lo
                && match p.kind {
                    Tk::Ident => !crate::rules::is_keyword(&p.text),
                    Tk::Close(')') | Tk::Gt | Tk::TupleIdx => true,
                    Tk::Punct => p.text == "!" || p.text == ">>",
                    _ => false,
                }
        });
        // `$a`, `$(` -- a metavariable or repetition in a macro transcriber
        // that reached here inside a brace body: a prefix, not a suffix.
        let is_prefix = toks.get(i + 1).map_or(false, |n| {
            n.span.lo == t.span.hi && matches!(n.kind, Tk::Ident | Tk::Open('('))
        });
        if !after_name && is_prefix {
            v.push(t.clone());
            continue;
        }
        if !after_name {
            let name = prev.filter(|p| p.kind == Tk::Ident).map(|p| p.text.clone()).unwrap_or_else(|| "f".into());
            return Err(JuxtError {
                msg: format!("`$` applies a name to nothing and is written tight against it: `{name}$`"),
                span: t.span,
            });
        }
        for (kind, text) in [(Tk::Open('('), "("), (Tk::Close(')'), ")")] {
            v.push(Token {
                // The `$`'s own context: a `$` a macro's transcriber wrote
                // belongs to that expansion, and the emitter must know it.
                ctx: t.ctx,
                kind,
                span: t.span,
                text: text.to_string(),
                line_start: None,
                line: t.line,
                synthetic: true,
                dollar: true,
                tilde: false,
            });
        }
    }
    Ok(v)
}

/// Compute the application fixups for the half-open expression region
/// `[from, to)`, recursing into parenthesised groups.
fn apply_region(toks: &[Token], from: usize, to: usize, out: &mut Vec<(usize, Jx)>) {
    let mut i = from;
    while i < to {
        rep_fixups(toks, i, to, out);
        // A prefix at the head binds after the call (`-fun x` is `-fun(x)`):
        // it is stepped over, and what follows is the head.
        if is_prefix_op(&toks[i]) {
            i += 1;
            continue;
        }
        let Some(head_end) = atom_end(toks, i, to) else {
            i += 1;
            continue;
        };
        // A repetition `$( .. )*` as a head: its body is Harsh -- statements
        // or expressions -- and is applied to on its own.
        if toks[i].kind == Tk::Punct && toks[i].text == "$" && i + 1 < head_end && toks[i + 1].kind == Tk::Open('(') {
            let close = ((i + 2)..head_end).rev().find(|&k| toks[k].kind == Tk::Close(')')).unwrap_or(head_end - 1);
            let mut seg = i + 2;
            let mut d = 0i32;
            for k in (i + 2)..close {
                match toks[k].kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => d -= 1,
                    Tk::Semi if d == 0 => {
                        apply_region(toks, seg, k, out);
                        seg = k + 1;
                    }
                    _ => {}
                }
            }
            if seg < close {
                apply_region(toks, seg, close, out);
            }
            i = head_end;
            continue;
        }
        // Collect the run of argument atoms following the head.
        let mut args: Vec<(usize, usize)> = Vec::new();
        let mut k = head_end;
        // A `(` with no partner before the region ends is the isolating paren
        // of a block-bodied argument -- `fold 0 (|acc, x|:` -- whose `)`
        // arrives with the block's tail. It is the last argument.
        let mut open_last = false;
        bracket_interiors(toks, i, head_end, out);
        range_groups(toks, i, head_end, out);
        let bang_head = head_end > i && toks[head_end - 1].kind == Tk::Punct && toks[head_end - 1].text == "!";
        while k < to {
            // A bracket right after a macro's bang is its first argument, an
            // array literal. Its elements are applied with the other
            // arguments, below, as any argument's are.
            if k == head_end && bang_head && toks[k].kind == Tk::Open('[') {
                if let Some(c) = matching_close_idx(toks, k, to) {
                    args.push((k, c + 1));
                    k = c + 1;
                    continue;
                }
            }
            // After a constructor, a single argument needs no parentheses
            // (the user, 2026-10-05): `Some &x`, `Some &mut x`, `Some mut x`,
            // `Some ref x`. A constructor is never an operand of bit-and, and
            // `mut` / `ref` are never operators.
            if k == head_end && args.is_empty() && is_constructor_head(toks, i, head_end) {
                if let Some(e) = prefixed_single_arg(toks, k, to) {
                    args.push((k, e));
                    k = e;
                    break;
                }
            }
            match atom_end(toks, k, to) {
                Some(e) => {
                    rep_fixups(toks, k, to, out);
                    bracket_interiors(toks, k, e, out);
                    args.push((k, e));
                    k = e;
                }
                None => {
                    if toks[k].kind == Tk::Open('(') && unmatched_to_end(toks, k, to) {
                        args.push((k, to));
                        open_last = true;
                        k = to;
                    }
                    break;
                }
            }
        }
        // The head may itself be a group -- `(add 10) 7` applies the closure
        // that `add 10` returns.
        if toks[i].kind == Tk::Open('(') {
            // A call isolated so that a tuple index or an index applies to
            // its result, `(f src).0`, `(f src)[i]`: Harsh's isolation, which
            // Rust's call syntax does not need -- `f(src).0` (2026-10-05).
            // An operation keeps them: `(a + b).0` needs them in Rust too.
            let mut group_end = head_end - 1;
            if let Some(c) = matching_close_idx(toks, i, head_end) {
                // The group's own contents only: an index after it,
                // `(g v)[f x]`, is applied once, as any index is (it was
                // applied twice, `f((x))`, found 0.7.3).
                group_end = c;
                // An index the same, tight after the group: `(cols l)[i]` is
                // `cols(l)[i]` (0.7.3).
                let indexed = toks.get(c + 1).map_or(false, |t| t.kind == Tk::TupleIdx || (t.kind == Tk::Open('[') && t.span.lo == toks[c].span.hi));
                let call = c > i + 1 && toks[i + 1].kind == Tk::Ident && atom_end(toks, i + 1, c).map_or(false, |e| e < c && is_application(toks, e, c));
                if indexed && call {
                    out.push((i, Jx::Drop));
                    out.push((c, Jx::Drop));
                }
            }
            split_group(toks, i + 1, group_end, out);
        }
        if args.is_empty() {
            i = head_end.max(i + 1);
            continue;
        }
        // A single parenthesised argument already delimits itself -- unless it
        // has top-level commas, in which case it is a tuple and still needs to
        // be wrapped: `f (a, b)` is `f((a, b))`, one argument.
        // The unit value `()` is a group too, and the one that must be wrapped
        // however many arguments there are: `f ()` is `f(())`.
        let is_unit = |a: usize, b: usize| toks[a].kind == Tk::Open('(') && b - a == 2;
        // An argument is a group only when its `(` closes at the argument's
        // end. Parentheses only group (the user's ruling, 2026-12-01): an
        // argument that starts with a group and goes on -- `(a)..(b)`,
        // `(v)[0]`, `(add 10)$`, `(f s).0` -- is one atom and keeps every
        // token. (It was taken for a group from its first `(`, which lost
        // the wrong tokens: `g (a)..(b)` was `g(a)..b`.)
        let is_group = |a: usize, b: usize| whole_group(toks, a, b);
        let single_group = args.len() == 1
            && is_group(args[0].0, args[0].1)
            && !is_unit(args[0].0, args[0].1)
            && !has_top_comma(toks, args[0].0 + 1, args[0].1 - 1);
        if open_last {
            // `f a (|x|:` -> `f(a, |x| {` .. `})`: the list opens before the
            // first argument, the isolating `(` goes, and the tail's `)`
            // closes the list. The earlier arguments' isolating parens are
            // redundant here as in any list of two or more.
            out.push((args[0].0, Jx::Open));
            for w in args.windows(2) {
                out.push((w[1].0, Jx::Comma));
            }
            // An open group that is a tuple -- `push ((lb - 1, if c:` --
            // keeps its `(`; the isolating one goes.
            let last_open = args[args.len() - 1].0;
            if !has_top_comma(toks, last_open + 1, to) {
                out.push((last_open, Jx::Drop));
            } else {
                // The tuple's `)` in the tail is the tuple's own, so the
                // list's `)` is owed after the block: `f (1, (P\ x = 1))` is
                // `f((1, P { x: 1 }))` (ShopBill's S1, 2026-10-05).
                out.push((to - 1, Jx::CloseAfterBlock));
            }
            // The open group's inside is Harsh too: `Some (if toks <- get c:`.
            apply_region(toks, last_open + 1, to, out);
            for (a, b) in &args[..(args.len() - 1)] {
                if is_group(*a, *b) && !is_unit(*a, *b) && !has_top_comma(toks, a + 1, b - 1) {
                    out.push((*a, Jx::Drop));
                    out.push((*b - 1, Jx::Drop));
                }
            }
            for (a, b) in &args[..(args.len() - 1)] {
                if is_group(*a, *b) {
                    split_group(toks, a + 1, b - 1, out);
                } else {
                    range_groups(toks, *a, *b, out);
                }
            }
            i = to;
            continue;
        }
        if !single_group {
            out.push((args[0].0, Jx::Open));
            for w in args.windows(2) {
                out.push((w[1].0, Jx::Comma));
            }
            // A closure whose parameter list ends the region owns the block
            // that follows, so its argument list closes after the `}`.
            let (la, lb) = args[args.len() - 1];
            let owns_block = closure_params_end(toks, la, lb) == Some(lb) && lb == to;
            out.push((lb - 1, if owns_block { Jx::CloseAfterBlock } else { Jx::Close }));
        }
        // With two or more arguments the inserted list already separates them,
        // so an argument's isolating parens are redundant. A group with
        // top-level commas is a tuple and keeps them.
        if args.len() > 1 {
            for (a, b) in &args {
                if is_group(*a, *b) && !is_unit(*a, *b) && !has_top_comma(toks, a + 1, b - 1) {
                    out.push((*a, Jx::Drop));
                    out.push((*b - 1, Jx::Drop));
                }
            }
        }
        // Each argument is itself an expression region. For a closure, the
        // params are not part of it -- only the body.
        for (a, b) in &args {
            if is_group(*a, *b) {
                split_group(toks, a + 1, b - 1, out);
            } else if let Some(p) = closure_params_end(toks, *a, *b) {
                if p < *b {
                    apply_region(toks, p, *b, out);
                }
            } else {
                apply_region(toks, *a, *b, out);
            }
        }
        i = k;
    }
}

/// A repetition in an expression, `$( .. )*`. When its body is one
/// parenthesised fragment, `$( ($x) )*`, the fragment is one argument and the
/// repetition is a comma list: the parens go and a `,` precedes the operator,
/// `$($x),*`. A repetition of bare tokens -- `$($arg)*` forwarding `tt`s --
/// is Rust's and is copied through. The same brick as rule 4's matcher,
/// read from the transcriber's side. `?` admits no separator.
fn rep_fixups(toks: &[Token], i: usize, to: usize, out: &mut Vec<(usize, Jx)>) {
    let Some(e) = metavar_end(toks, i, to) else { return };
    if toks[i + 1].kind != Tk::Open('(') {
        return;
    }
    let has_op = toks[e - 1].kind == Tk::Punct;
    let close = if has_op { e - 2 } else { e - 1 };
    // Body is exactly one group?
    let a = i + 2;
    if a >= close || toks[a].kind != Tk::Open('(') {
        return;
    }
    let mut d = 0i32;
    let mut b = None;
    for k in a..close {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                d -= 1;
                if d == 0 {
                    b = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(b) = b else { return };
    if b + 1 != close {
        return;
    }
    out.push((a, Jx::Drop));
    out.push((b, Jx::Drop));
    if has_op && toks[e - 1].text != "?" {
        out.push((e - 1, Jx::Comma));
    }
}

/// The `(` at `i` has no partner in `[i, to)`.
fn unmatched_to_end(toks: &[Token], i: usize, to: usize) -> bool {
    let mut d = 0i32;
    for k in i..to {
        match toks[k].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => {
                d -= 1;
                if d == 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// A comma at depth zero -- outside any bracket, and outside a closure's
/// prototype `|a, b|`, whose commas separate parameters, not tuple elements.
fn has_top_comma(toks: &[Token], from: usize, to: usize) -> bool {
    let mut d = 0i32;
    let mut in_proto = false;
    for i in from..to {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Punct if d == 0 && toks[i].text == "|" => in_proto = !in_proto,
            // A `\` at depth zero: the commas after it are a struct's
            // field list, not a tuple's.
            Tk::Backslash if d == 0 => return false,
            Tk::Comma if d == 0 && !in_proto => return true,
            _ => {}
        }
    }
    false
}

/// Inside `( … )`, split at top-level commas and treat each part as its own
/// expression region. A group with commas is a tuple; its elements are still
/// expressions.
fn split_group(toks: &[Token], from: usize, to: usize, out: &mut Vec<(usize, Jx)>) {
    let mut d = 0i32;
    let mut start = from;
    for i in from..to {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Comma if d == 0 => {
                apply_region(toks, start, i, out);
                start = i + 1;
            }
            _ => {}
        }
    }
    apply_region(toks, start, to, out);
}

/// Expression regions of one logical line, given whether it sits in a
/// statement block.
pub fn regions(toks: &[Token], stmt_block: bool, is_header: bool) -> Vec<(usize, usize)> {
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    if sig.is_empty() {
        return Vec::new();
    }
    let end = *sig.last().unwrap() + 1;
    let first = toks[sig[0]].text.as_str();

    // An attribute is an application inside its brackets: `#[derive Debug
    // Clone]` is `derive` applied to two names; `#[cfg (feature = "x")]`
    // is `cfg` applied to one isolated argument.
    if toks[sig[0]].kind == Tk::Hash {
        let mut out = Vec::new();
        let mut i = sig[0];
        while i < end {
            if toks[i].kind == Tk::Open('[') {
                if let Some(c) = matching_close_idx(toks, i, end) {
                    out.push((i + 1, c));
                    i = c + 1;
                    continue;
                }
            }
            i += 1;
        }
        return out;
    }

    // `union U\\ a: u32, b: f32` inline: `union` is a contextual keyword, so
    // it is not refused as a callee the way `struct` is, and `union U` was
    // read as an application and emitted `union(U) {` (found 2026-09-20).
    // It is a declaration exactly when a name follows and then the `\\`, the
    // generics, or nothing; `union a b` stays a call to a function so named.
    {
        let mut k = 0;
        while k < sig.len() && crate::rules::MODIFIERS.contains(&toks[sig[k]].text.as_str()) && !toks[sig[k]].is_kw("const") {
            k += 1;
        }
        if k + 1 < sig.len() && toks[sig[k]].text == "union" && toks[sig[k + 1]].kind == Tk::Ident {
            let after = sig.get(k + 2).map(|&i| &toks[i].kind);
            if matches!(after, None | Some(Tk::Backslash) | Some(Tk::Lt)) {
                return Vec::new();
            }
        }
    }
    if is_header {
        // A `fn` header is a signature: only the parameter patterns juxtapose.
        // Every other header juxtaposes whole, because a match arm's pattern,
        // an `if let` pattern and a scrutinee are all ordinary applications.
        let has_fn = sig.iter().any(|&i| toks[i].is_kw("fn"));
        // `macro_rules! name:` is a definition, not an application.
        if toks[sig[0]].is_kw("macro_rules") {
            return Vec::new();
        }
        if !has_fn {
            // The region ends at the block-opening colon. A `do` immediately
            // before it is the synonym marker, not part of the expression, so
            // `f || do:` presents `||` as the last atom just as `f ||:` does.
            let mut stop = *sig.last().unwrap();
            if sig.len() >= 2 && toks[sig[sig.len() - 2]].is_kw("do") {
                stop = sig[sig.len() - 2];
            }
            return if sig[0] < stop { vec![(sig[0], stop)] } else { Vec::new() };
        }
        // `let PAT = EXPR else:` has no scrutinee keyword but is still an
        // ordinary statement up to the block-opening colon.
        if toks[sig[0]].is_kw("let") {
            return vec![(sig[0], *sig.last().unwrap())];
        }
        // A `fn` header: parameter *patterns* juxtapose, so
        // `Query params: Query<HelloParams>` becomes `Query(params): ..`.
        // Only the inside of each parameter group is exposed; the types and
        // the signature itself are not.
        if sig.iter().any(|&i| toks[i].is_kw("fn")) {
            let mut out = Vec::new();
            let mut d = 0i32;
            let mut start = None;
            for &i in &sig {
                match toks[i].kind {
                    Tk::Open('(') => {
                        d += 1;
                        if d == 1 {
                            start = Some(i + 1);
                        }
                    }
                    Tk::Close(')') => {
                        d -= 1;
                        if d == 0 {
                            if let Some(s) = start.take() {
                                // Each parameter's *pattern* -- up to its
                                // type colon -- juxtaposes; the type does
                                // not, so `impl Fn(i32, i32)` keeps its
                                // argument list rather than becoming a
                                // tuple.
                                let mut seg = s;
                                let mut dd = 0i32;
                                let mut colon: Option<usize> = None;
                                for j in s..i {
                                    match toks[j].kind {
                                        Tk::Open(_) => dd += 1,
                                        Tk::Close(_) => dd -= 1,
                                        Tk::Colon if dd == 0 && colon.is_none() => colon = Some(j),
                                        Tk::Comma if dd == 0 => {
                                            out.push((seg, colon.unwrap_or(j)));
                                            seg = j + 1;
                                            colon = None;
                                        }
                                        _ => {}
                                    }
                                }
                                if seg < i {
                                    out.push((seg, colon.unwrap_or(i)));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            return out;
        }
        return Vec::new();
    }

    // A macro call at item level -- `compile_error! "msg"`, a crate's
    // `define_x! a b` -- is applied as it is in a block: Harsh is a superset
    // of Rust, and an item may be a macro call. It was left unapplied,
    // `compile_error! "msg";`, invalid Rust (found 2026-09-24, when a derive
    // emitted one).
    let item_macro = !stmt_block
        && sig.len() >= 2
        && toks[sig[0]].kind == Tk::Ident
        && toks[sig[1]].text == "!"
        && toks[sig[0]].span.hi == toks[sig[1]].span.lo;
    if item_macro {
        return regions(toks, true, is_header);
    }

    if !stmt_block {
        // A tuple struct's payload, `struct Meters f64`, `struct Pair i32
        // i32`: an application after the name and its generics. And a
        // variant's, `Tuple i32 String`, on its own line in an enum body:
        // a bare name applied to types. A field line, `x: f64`, holds a
        // colon and is left alone.
        {
            let mut k = 0;
            while k < sig.len() && crate::rules::MODIFIERS.contains(&toks[sig[k]].text.as_str()) && !toks[sig[k]].is_kw("const") {
                k += 1;
                if k < sig.len() && toks[sig[k]].kind == Tk::Open('(') {
                    while k < sig.len() && toks[sig[k]].kind != Tk::Close(')') {
                        k += 1;
                    }
                    k += 1;
                }
            }
            if k < sig.len() && (toks[sig[k]].is_kw("struct") || toks[sig[k]].is_kw("union")) {
                // No name: nothing to apply, and rustc names the error
                // (`pub struct` alone panicked here; found by 0.13's fuzzing).
                if k + 1 >= sig.len() {
                    return Vec::new();
                }
                // Past the name and its generics.
                let mut j = k + 2;
                if j < sig.len() && toks[sig[j]].kind == Tk::Lt {
                    let mut d = 0i32;
                    while j < sig.len() {
                        match toks[sig[j]].kind {
                            Tk::Lt => d += 1,
                            Tk::Gt => {
                                d -= 1;
                                if d == 0 {
                                    j += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                }
                // The name applies to the payload; the generics stand
                // between them and are skipped by the region's shape
                // (`MyBox<T> T`: head `MyBox<T>`, argument `T`).
                let start = sig[k + 1];
                let stop = if j < sig.len() && toks[sig[j]].kind == Tk::Open('[') { sig[j] } else { end };
                let has_generics = k + 2 < sig.len() && toks[sig[k + 2]].kind == Tk::Lt;
                if j < sig.len() && stop > start && !has_generics {
                    return vec![(start, stop)];
                }
                return Vec::new();
            }
            let no_colon = !sig.iter().any(|&i| matches!(toks[i].kind, Tk::Colon | Tk::Eq | Tk::Semi | Tk::Hash));
            let first_ok = toks[sig[0]].kind == Tk::Ident && !crate::rules::is_keyword(&toks[sig[0]].text) && !crate::rules::BLOCK_KEYWORDS.contains(&toks[sig[0]].text.as_str());
            if !is_header && no_colon && first_ok && sig.len() > 1 && toks[sig[1]].kind != Tk::Open('{') && toks[sig[1]].kind != Tk::Punct {
                return vec![(sig[0], end)];
            }
        }
        // A `const` or `static` item: its value after `=` is an expression.
        let mut k = 0;
        // (`const` is a modifier too, of `fn`; here it is the item itself.)
        while k < sig.len()
            && crate::rules::MODIFIERS.contains(&toks[sig[k]].text.as_str())
            && !toks[sig[k]].is_kw("const")
        {
            k += 1;
            if k < sig.len() && toks[sig[k]].kind == Tk::Open('(') {
                while k < sig.len() && toks[sig[k]].kind != Tk::Close(')') {
                    k += 1;
                }
                k += 1;
            }
        }
        if k < sig.len() && (toks[sig[k]].is_kw("const") || toks[sig[k]].is_kw("static")) {
            let mut d = 0i32;
            for &i in &sig[k..] {
                match toks[i].kind {
                    Tk::Open(_) => d += 1,
                    Tk::Close(_) => d -= 1,
                    Tk::Eq if d == 0 => return vec![(i + 1, end)],
                    _ => {}
                }
            }
        }
        // Not a statement -- an item, a field, a macro arm. A brace body on
        // the line is Harsh nonetheless: `name! { .. }`, or a macro arm's
        // transcriber `=> { .. }`. Its inside is an expression region.
        let mut out = Vec::new();
        let mut i = sig[0];
        while i < end {
            if toks[i].kind == Tk::Open('{') && i > 0 {
                let p = &toks[i - 1];
                let macro_body = (p.kind == Tk::Punct && p.text == "!") || p.kind == Tk::FatArrow;
                if macro_body {
                    if let Some(c) = matching_close_idx(toks, i, end) {
                        out.push((i + 1, c));
                        i = c + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
        return out;
    }

    match first {
        // Both sides juxtapose: `let Some p = prev` binds a pattern, and the
        // pattern grammar is the same as application. `let` and `mut` are not
        // callable, so the binding keywords cannot start a run.
        "let" | "const" | "static" => vec![(sig[0], end)],
        "use" | "mod" | "type" | "impl" | "struct" | "enum" | "trait" | "fn" | "where"
        | "macro_rules" => Vec::new(),
        "return" | "break" => vec![(sig[0] + 1, end)],
        _ => vec![(sig[0], end)],
    }
}

/// A macro applied to a single parenthesised group with top-level commas is
/// almost always Rust call syntax written by mistake. A macro taking a tuple is
/// vanishingly rare, and `m! ((a, b))` still expresses it, so this is rejected.
pub fn check(toks: &[Token], stmt_block: bool, is_header: bool) -> Result<(), JuxtError> {
    // A name and the group that isolates its argument are separated by a
    // space. Written tight, `f(x)` reads as Rust's call, and Harsh has no
    // call syntax: `f (x)`, or `f x` when the argument is one token.
    for i in 0..toks.len().saturating_sub(1) {
        let (a, b) = (&toks[i], &toks[i + 1]);
        // A macro's bang is glued to its name; a bare `!` is negation, and
        // `!(a && b)` is Rust's, kept.
        let bang = a.kind == Tk::Punct && a.text == "!" && i > 0 && toks[i - 1].kind == Tk::Ident && toks[i - 1].span.hi == a.span.lo;
        let name = a.kind == Tk::Ident || bang;
        if name && b.kind == Tk::Open('(') && !b.synthetic && !b.dollar && a.span.hi == b.span.lo {
            let what = if a.text == "!" { "a macro" } else { "a name" };
            return Err(JuxtError {
                msg: format!(
                    "`{}(`: {what} and the group isolating its argument are separated by a space, `{} (..)`; a single-token argument needs no parens, `{} x`",
                    a.text, a.text, a.text
                ),
                span: b.span,
            });
        }
    }
    for (a, b) in regions(toks, stmt_block, is_header) {
        check_region(toks, a, b)?;
        check_spacing(toks, a, b, is_header)?;
    }
    Ok(())
}

/// Rust's binding power of a binary operator at `k`, loosest first; `None`
/// when the token is not a binary operator there -- a prefix, a closure's
/// bar, a generic list's angle. Juxtaposition (25) binds tighter than every
/// one, the chain `<-` (20) tighter than the rest, then a prefix (15).
fn binop_prec(toks: &[Token], a: usize, k: usize) -> Option<u8> {
    let t = &toks[k];
    let operand_before = k > a && ends_operand(&toks[k - 1]);
    let p = match t.kind {
        Tk::LArrow => 20,
        Tk::DotDot => 4,
        // `<` and `>` are a comparison or a generic list's brackets --
        // `.<Vec<u8>>` -- and only the comparison is an operator. Written
        // tight, `a<b` is left to rustc: a generic list is tight too.
        Tk::Lt | Tk::Gt => {
            if (k > a && toks[k - 1].kind == Tk::Dot) || (t.kind == Tk::Gt && closes_turbofish(toks, a, k + 1)) || in_turbofish(toks, a, k)
                || (a..k).any(|j| toks[j].kind == Tk::Ident && matches!(toks[j].text.as_str(), "impl" | "struct" | "enum" | "trait" | "type" | "union" | "fn"))
                || in_type_position(toks, a, k)
            {
                return None;
            }
            7
        }
        Tk::Ident if t.text == "as" => 14,
        Tk::Punct => match t.text.as_str() {
            "||" => 5,
            "&&" => 6,
            "==" | "!=" | "<=" | ">=" => 7,
            "^" => 9,
            "&" => 10,
            "<<" | ">>" => 11,
            "+" | "-" => 12,
            "*" | "/" | "%" => 13,
            _ => return None,
        },
        _ => return None,
    };
    // `&`, `&&`, `-`, `*` are binary only after an operand, and not when they
    // start an argument (`f -1`, `fun &x`).
    if t.kind == Tk::Punct && !operand_before {
        return None;
    }
    if t.kind == Tk::Punct && prefixed_atom_end(toks, k, toks.len()).is_some() {
        return None;
    }
    Some(p)
}

/// Is `toks[k]` the `!` of a macro's name, tight after it: `vec!`?
fn is_macro_bang(toks: &[Token], a: usize, k: usize) -> bool {
    let t = &toks[k];
    t.kind == Tk::Punct && t.text == "!" && !t.tilde && k > a && toks[k - 1].kind == Tk::Ident && toks[k - 1].span.hi == t.span.lo
}

/// Does `t` end an operand -- a name, a literal, a closer?
fn ends_operand(t: &Token) -> bool {
    match t.kind {
        Tk::Ident => !NOT_CALLABLE.contains(&t.text.as_str()) || t.text == "await",
        Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::TupleIdx | Tk::Close(_) | Tk::Lifetime => true,
        Tk::Punct => t.text == "?" || t.text == "$",
        _ => false,
    }
}

/// A boundary no operand reaches over.
fn is_boundary(t: &Token) -> bool {
    match t.kind {
        Tk::Comma | Tk::Semi | Tk::Colon | Tk::FatArrow | Tk::Eq | Tk::PipeFwd | Tk::PipeBack | Tk::Backslash | Tk::Hash => true,
        // A pattern's binding, `v @ 1..=5`.
        Tk::Punct if t.text == "@" => true,
        Tk::Ident => NOT_CALLABLE.contains(&t.text.as_str()) && !matches!(t.text.as_str(), "mut" | "as" | "await"),
        Tk::Punct => matches!(
            t.text.as_str(),
            "|" | "->" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "&=" | "|=" | "<<=" | ">>="
        ),
        _ => false,
    }
}

/// One operand of the operator at `k`, by precedence: the tokens that bind
/// before it, walking left (`dir < 0`) or right. Returns its span of token
/// indexes and whether a space separates two of its parts at its own level.
fn operand(toks: &[Token], a: usize, b: usize, k: usize, p: u8, left: bool) -> (usize, usize, bool) {
    let mut lo = k;
    let mut hi = k + 1;
    let mut gap = false;
    if left {
        let mut j = k;
        while j > a {
            let t = &toks[j - 1];
            let start = match t.kind {
                Tk::Close('}') => break,
                Tk::Close(_) => match open_of(toks, a, j - 1) {
                    Some(o) => o,
                    None => break,
                },
                Tk::Open(_) => break,
                _ if is_boundary(t) => break,
                _ => {
                    if let Some(q) = binop_prec(toks, a, j - 1) {
                        if q < p {
                            break;
                        }
                    } else if is_prefix_op(t) && 15 <= p && !(j - 1 > a && ends_operand(&toks[j - 2])) {
                        // A prefix at the head binds after the chain: `-x<-abs$`
                        // is `-(x.abs())`. One that starts an argument is part
                        // of the call: `fun &x<-len$`.
                        break;
                    }
                    j - 1
                }
            };
            if j < k && toks[j].span.lo > toks[j - 1].span.hi && !toks[j].synthetic {
                gap = true;
            }
            j = start;
            lo = j;
        }
        (lo, k, gap)
    } else {
        let mut j = k + 1;
        while j < b {
            let t = &toks[j];
            let next = match t.kind {
                Tk::Open('{') => break,
                Tk::Open(_) => match matching_close_idx(toks, j, b) {
                    Some(c) => c + 1,
                    None => break,
                },
                Tk::Close(_) => break,
                _ if is_boundary(t) => break,
                _ => {
                    if let Some(q) = binop_prec(toks, a, j) {
                        if q <= p {
                            break;
                        }
                    }
                    j + 1
                }
            };
            if j > k + 1 && toks[j].span.lo > toks[j - 1].span.hi && !toks[j].synthetic {
                gap = true;
            }
            j = next;
            hi = j;
        }
        (k + 1, hi, gap)
    }
}

/// The `(` of the group whose `)` is at `c`.
fn open_of(toks: &[Token], a: usize, c: usize) -> Option<usize> {
    let mut d = 0i32;
    let mut j = c + 1;
    while j > a {
        j -= 1;
        match toks[j].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                d -= 1;
                if d == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
    }
    None
}

/// Spacing agrees with precedence (the user's ruling, 2026-12-02): Rust's
/// precedence decides the meaning, and a line whose spacing says otherwise is
/// refused. An operator written tight binds, to the eye, before what is
/// spaced around it; when one of its operands holds a space -- a call, or a
/// spaced operator binding tighter -- the eye and the compiler disagree:
/// `fun x+1` is `fun(x) + 1`, `0..n - 1` is `0..(n - 1)`, `take 0..3` is
/// `take(0)..3`. Equal spacing never misleads: `0..n-1`, `2 + fun x - 1`.
fn check_spacing(toks: &[Token], a: usize, b: usize, is_header: bool) -> Result<(), JuxtError> {
    // A macro's brace body is its DSL's, `view! { <input /> }`: not judged.
    let mut skip_to = a;
    for k in a..b {
        if k < skip_to {
            continue;
        }
        let t = &toks[k];
        if t.kind == Tk::Open('{') && k > a && toks[k - 1].kind == Tk::Punct && toks[k - 1].text == "!" {
            if let Some(c) = matching_close_idx(toks, k, b) {
                skip_to = c + 1;
                continue;
            }
        }
        if t.synthetic {
            continue;
        }
        // A unary minus stands against what it negates (the user, 2026-12-06):
        // `x + - y`, `x - - y`, `let z = - y`, `(- 1)` are refused, `-y`. The
        // space carries no meaning and reads as a binary minus missing its
        // left side, beside `<-` and the reserved `<<-`. A minus after an
        // operand is binary, spaced or tight; a section's (`||- 1||`) has
        // its operand written in by then. Supersedes "`(- 1)` is `-1`"
        // (2026-12-03).
        if t.kind == Tk::Punct
            && t.text == "-"
            && (k == a || !ends_operand(&toks[k - 1]))
            && k + 1 < b
            && toks[k + 1].span.lo > t.span.hi
            && !is_boundary(&toks[k + 1])
            && !matches!(toks[k + 1].kind, Tk::Close(_))
        {
            let end = atom_end(toks, k + 1, b).unwrap_or(k + 2).min(b);
            let operand = show_source(&toks[(k + 1)..end]);
            return Err(JuxtError {
                msg: format!("`- {operand}`: a unary minus stands against what it negates, `-{operand}`"),
                span: Span { lo: t.span.lo, hi: toks[k + 1].span.hi },
            });
        }
        let Some(p) = binop_prec(toks, a, k) else { continue };
        // `<<-` is reserved, for a bind a later Harsh may have (the user,
        // 2026-12-06): until 0.14 `x <<- 1` was `x << -1`, a shift by a
        // negative, and it must not change meaning after 1.0. However it is
        // spaced, the three characters together are refused.
        if t.text == "<<" && toks.get(k + 1).map_or(false, |n| n.kind == Tk::Punct && n.text == "-" && n.span.lo == t.span.hi && !n.synthetic) {
            let l = show_source(&toks[(k - 1).max(a)..k]);
            return Err(JuxtError {
                msg: format!("`<<-` is reserved for a future binding form; a shift by a negative is written `{l} << -…`, spaced, the `-` against its operand"),
                span: Span { lo: t.span.lo, hi: toks[k + 1].span.hi },
            });
        }
        // `<<` and `>>` may close nested generic lists, `.<Vec<Vec<u8>>>`.
        // A header's angles are its types', `fn f (v: &[&'a T]) -> Option<(Vec<&'a T>, usize)>:`.
        if matches!(t.text.as_str(), "<<" | ">>") || (is_header && matches!(t.kind, Tk::Lt | Tk::Gt)) {
            continue;
        }
        let tight_l = k > a && toks[k - 1].span.hi == t.span.lo && !is_boundary(&toks[k - 1]) && !matches!(toks[k - 1].kind, Tk::Open(_));
        let tight_r = k + 1 < b && toks[k + 1].span.lo == t.span.hi && !is_boundary(&toks[k + 1]) && !matches!(toks[k + 1].kind, Tk::Close(_));
        let range = t.kind == Tk::DotDot;
        // A range may lack a bound: `..n`, `1..`. Every other operator is
        // tight on both sides to count.
        let has_l = k > a && ends_operand(&toks[k - 1]);
        let has_r = k + 1 < b && !is_boundary(&toks[k + 1]) && !matches!(toks[k + 1].kind, Tk::Close(_));
        let tight = if range { (has_l || has_r) && (!has_l || tight_l) && (!has_r || tight_r) } else { tight_l && tight_r };
        // An operator is tight on both sides or spaced on both (the user,
        // 2026-12-03, as for `<-`): `f x+ 1` looks like `f(x + 1)` and is
        // `f(x) + 1`. Space on the left only, `a -b`, starts an argument and
        // never reaches here. `<-` has its own message, in layout.
        if !tight && has_l && has_r && tight_l != tight_r && t.kind == Tk::Punct || (!tight && has_l && has_r && tight_l != tight_r && matches!(t.kind, Tk::Lt | Tk::Gt)) {
            if t.kind == Tk::LArrow || toks[k - 1].synthetic || toks[k + 1].synthetic {
                continue;
            }
            let op = t.text.as_str();
            let l = show_source(&toks[(k - 1)..k]);
            let mut s = k + 1;
            while s + 1 < b && is_prefix_op(&toks[s]) {
                s += 1;
            }
            let r_end = atom_end(toks, s, b).unwrap_or(s + 1).min(b);
            let r = show_source(&toks[(k + 1)..r_end]);
            let msg = if tight_l {
                format!("`{l}{op} {r}`: an operator is tight on both sides or spaced on both, `{l}{op}{r}` or `{l} {op} {r}`")
            } else {
                format!("`{l} {op}{r}`: an operator is tight on both sides or spaced on both, `{l}{op}{r}` or `{l} {op} {r}`")
            };
            return Err(JuxtError { msg, span: t.span });
        }
        if !tight {
            continue;
        }
        // `flags&mask` is bit-and, tight like `a-b` and `a*b` (the user,
        // 2026-12-03; refused for a day): only `flags &mask` passes a
        // reference.
        let (ll, lh, lgap) = if tight_l { operand(toks, a, b, k, p, true) } else { (k, k, false) };
        // `<-`'s right side is a method and its own arguments.
        let (rl, rh, rgap) = if tight_r && t.kind != Tk::LArrow { operand(toks, a, b, k, p, false) } else { (k + 1, (k + 2).min(b), false) };
        if !lgap && !rgap {
            continue;
        }
        let op = t.text.as_str();
        let l = show_source(&toks[ll..lh]);
        let r = show_source(&toks[rl..rh]);
        let whole = format!("{l}{op}{r}");
        let fix = if lgap && rgap {
            format!("`({l}){op}({r})`")
        } else if lgap {
            // The last part of the left operand goes with the operator in the
            // reading the eye suggests: `take (0..3)`.
            let mut last = lh;
            let mut j = lh;
            while j > ll {
                j -= 1;
                if toks[j].span.hi < toks[j + 1].span.lo {
                    last = j + 1;
                    break;
                }
            }
            let head = show_source(&toks[ll..last]);
            let tail = show_source(&toks[last..lh]);
            // Only after a call: its last argument may be what was meant.
            if last > ll && ends_operand(&toks[last - 1]) {
                format!("`({l}){op}{r}`, or `{head} ({tail}{op}{r})`")
            } else {
                format!("`({l}){op}{r}`")
            }
        } else {
            format!("`{l}{op}({r})`")
        };
        let spaced = if range { String::new() } else { format!(", or space the `{op}`, `{l} {op} {r}`") };
        return Err(JuxtError {
            msg: format!(
                "the spacing contradicts precedence: in `{whole}`, the tight `{op}` binds last; isolate what goes together, {fix}{spaced}"
            ),
            span: t.span,
        });
    }
    Ok(())
}

/// The macro-tuple check over one expression region.
fn check_region(toks: &[Token], a: usize, b: usize) -> Result<(), JuxtError> {
    let mut i = a;
    while i < b {
        // A group's inside is a region of its own: `f (vec! [1, 2])` is
        // checked as `vec! [1, 2]` is. Until 2026-09-22 the walk stepped over
        // a parenthesised head without looking in.
        if matches!(toks[i].kind, Tk::Open('(') | Tk::Open('[')) {
            if let Some(c) = matching_close_idx(toks, i, b) {
                check_region(toks, i + 1, c)?;
            }
        }
        if is_prefix_op(&toks[i]) {
            i += 1;
            continue;
        }
        let Some(head_end) = atom_end(toks, i, b) else {
            i += 1;
            continue;
        };
        // An index or a group inside the atom is a region too: `v[x..h a]`,
        // `x..(f 0..g y)`.
        {
            let mut k = i + 1;
            while k < head_end {
                if matches!(toks[k].kind, Tk::Open('[') | Tk::Open('(')) {
                    if let Some(c) = matching_close_idx(toks, k, head_end) {
                        check_region(toks, k + 1, c)?;
                        k = c + 1;
                        continue;
                    }
                }
                k += 1;
            }
        }
        // A `~` call's stream is its macro's (3.1.1): the `!` rules below
        // never judge it. Found 2026-09-22: `filled~ [0u8; 2]` and the
        // guide's own `pair~ (1, 2)` were refused on the raw path the editor
        // and the formatter's guard read.
        // Is the atom at `i` an argument of what precedes it, or a head?
        let prev_k = (a..i).rev().find(|&k| !toks[k].is_comment());
        let prev = prev_k.map(|k| &toks[k]);
        // After a prefix that starts an argument (`g -1`, `f &x`) the atom is
        // that argument.
        // A macro's `!` is a callee too (found 2026-12-06: `vec! -3.0 4.0`
        // was refused, though `vec! -x 4` and `f -3.0 4.0` were not).
        let prefixed_arg = prev_k.map_or(false, |pk| is_prefix_op(&toks[pk]) && pk > a && (ends_operand(&toks[pk - 1]) || is_macro_bang(toks, a, pk - 1)) && prefixed_atom_end(toks, pk, b).is_some());
        let is_arg = prefixed_arg || prev.map_or(false, |p| match p.kind {
            Tk::Ident => !NOT_CALLABLE.contains(&p.text.as_str()),
            Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::TupleIdx | Tk::Close(_) => true,
            Tk::Punct => p.text == "!" || p.text == "$" || (p.text == ">>" && closes_turbofish(toks, a, i)),
            // The `>` of a turbofish ends its atom: `f.<u8> 1 2` applies
            // (found 2026-10-04). A comparison's `>` does not.
            Tk::Gt => closes_turbofish(toks, a, i),
            _ => false,
        });
        let applied = head_end < b && atom_end(toks, head_end, b).is_some();
        // A literal cannot be applied (ruled 2026-09-22, A3): `x = 1 b` was
        // `1(b)`, and `assert_eq! a + 1 b` was `assert_eq!(a) + 1(b)`, both
        // silently. A literal is a head -- not an argument -- when what
        // precedes it does not end an atom: an operator, `=`, a keyword, an
        // opener, or nothing.
        if matches!(toks[i].kind, Tk::Int | Tk::Float | Tk::Str | Tk::Char) && applied && !is_arg {
            let next = &toks[head_end];
            return Err(JuxtError {
                msg: format!(
                    "a literal cannot be applied: `{} {}`; if the literal ends an argument that has an operator in it, isolate that argument in parentheses, as in `(a + 1) b`",
                    toks[i].text, next.text
                ),
                span: next.span,
            });
        }
        let is_macro = head_end > a && toks[head_end - 1].text == "!" && !toks[head_end - 1].tilde;
        // A macro applied to one array literal and nothing else is Rust's
        // bracket call written in Harsh, where it now means something else:
        // `vec! [1, 2, 3]` is a vector holding one array. Refused, both
        // spellings named; `vec! ([1, 2, 3])` says one array on purpose.
        // (Ruled 2026-09-22, A1.)
        if is_macro && head_end < b && toks[head_end].kind == Tk::Open('[') {
            if let Some(c) = matching_close_idx(toks, head_end, b) {
                if !(c + 1 < b && atom_end(toks, c + 1, b).is_some()) {
                    let name = toks[head_end - 2].text.clone();
                    let repeat = toks[(head_end + 1)..c].iter().any(|t| t.kind == Tk::Semi);
                    let want = if repeat {
                        format!("Rust's `{name}![x; n]` is `{name}! {{ x; n }}` in Harsh")
                    } else if c == head_end + 1 {
                        format!("Rust's `{name}![]` is `{name}!$` in Harsh")
                    } else {
                        format!("Rust's `{name}![a, b]` is `{name}! a b` in Harsh")
                    };
                    return Err(JuxtError {
                        msg: format!(
                            "`{name}! [..]` passes one array to the macro: {want}; to pass one array on purpose, isolate it, `{name}! ([..])`"
                        ),
                        span: toks[head_end].span,
                    });
                }
            }
        }
        // `f arr [1]`: the `[` is spaced, so it is an index -- but of what?
        // Of `arr`, the reader means; of `f(arr)`, the rule would say. Neither
        // reading is taken: the line is refused with both spellings named.
        // (A `[` right after a function's head is an index of the head with
        // no argument in between. After a macro's bang it is the first
        // argument, handled above.) A macro too, once it has an argument:
        // `assert_eq! v [1, 2]` is refused like `f arr [1]`.
        {
            let mut k = head_end;
            let mut nargs = 0;
            while k < b {
                match atom_end(toks, k, b) {
                    Some(e) => {
                        nargs += 1;
                        k = e;
                    }
                    None => break,
                }
            }
            if nargs > 0 && k < b && toks[k].kind == Tk::Open('[') && toks[k].span.lo > toks[k - 1].span.hi {
                let prev = &toks[k - 1];
                return Err(JuxtError {
                    msg: format!(
                        "`{} [` inside an application: write `{}[..]` for the element, or `({} [..])` to make it one argument",
                        prev.text, prev.text, prev.text
                    ),
                    span: toks[k].span,
                });
            }
        }
        if is_macro && head_end < b && toks[head_end].kind == Tk::Open('(') {
            if let Some(e) = atom_end(toks, head_end, b) {
                // A macro is applied like a function: `matches! x (Some n if n > 1)`.
                // A parenthesised list is a tuple, and one is never what a
                // macro was meant to receive, so it is rejected outright.
                if has_top_comma(toks, head_end + 1, e - 1) && e >= b {
                    return Err(JuxtError {
                        msg: "a macro takes juxtaposed arguments, not a parenthesised \
                              list; write `m! a b` (or `m! ((a, b))` for a tuple)"
                            .into(),
                        span: toks[head_end].span,
                    });
                }
            }
        }
        i = head_end.max(i + 1);
    }
    Ok(())
}

/// Fixups for one logical line.
pub fn fixups(toks: &[Token], stmt_block: bool, is_header: bool) -> Vec<(usize, Jx)> {
    let mut out = Vec::new();
    let regs = regions(toks, stmt_block, is_header);
    for &(a, b) in &regs {
        // A trailing `;` is not part of the expression.
        let mut b = b;
        while b > a && (toks[b - 1].kind == Tk::Semi || toks[b - 1].is_comment()) {
            b -= 1;
        }
        apply_region(toks, a, b, &mut out);
    }
    type_app_fixups(toks, &regs, &mut out);
    tuple_struct_fixups(toks, &mut out);
    if !is_header {
        grouping_fixups(toks, &mut out);
    }
    out
}

/// `struct MyBox<T> T`, `struct Pair<A, B> A B`: a tuple struct whose
/// payload follows its generics. The name-with-generics is not an
/// expression atom, so the payload is applied as a bare argument list.
fn tuple_struct_fixups(toks: &[Token], out: &mut Vec<(usize, Jx)>) {
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    let mut k = 0;
    while k < sig.len() && crate::rules::MODIFIERS.contains(&toks[sig[k]].text.as_str()) && !toks[sig[k]].is_kw("const") {
        k += 1;
        if k < sig.len() && toks[sig[k]].kind == Tk::Open('(') {
            while k < sig.len() && toks[sig[k]].kind != Tk::Close(')') {
                k += 1;
            }
            k += 1;
        }
    }
    if !(k + 2 < sig.len() && toks[sig[k]].is_kw("struct") && toks[sig[k + 2]].kind == Tk::Lt) {
        return;
    }
    // Past the generics.
    let mut j = k + 2;
    let mut d = 0i32;
    while j < sig.len() {
        match toks[sig[j]].kind {
            Tk::Lt => d += 1,
            Tk::Gt => {
                d -= 1;
                if d == 0 {
                    j += 1;
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    if j >= sig.len() || toks[sig[j]].kind == Tk::Open('[') || toks[sig[j]].kind == Tk::Semi {
        return;
    }
    let mut args: Vec<(usize, usize)> = Vec::new();
    let mut e = sig[j];
    let stop = sig.iter().find(|&&i| i >= e && toks[i].kind == Tk::Open('[')).copied().unwrap_or(toks.len());
    while e < stop {
        match atom_end(toks, e, stop) {
            // A prefixed argument after the tail's `)`: `f (P\ x = 1) &t`.
            Some(n) if toks[e].kind != Tk::Punct || prefixed_atom_end(toks, e, toks.len()).is_some() => {
                args.push((e, n));
                e = n;
            }
            _ => break,
        }
    }
    if !args.is_empty() {
        apply_args(toks, &args, out);
    }
}

/// The parenthesised types are applications too: `Fn i32 -> i32`,
/// `Fn (i32) (f64) -> i32`, `fn (x: i32) (y: f64) -> &str`, `FnOnce$`.
/// `Fn`, `FnMut` and `FnOnce` are only ever types; a `fn` is a type when
/// what precedes it says so (`:`, `->`, `<`, `&`, `dyn`, `impl`, `(`, `,`).
/// Types lie outside the expression regions, so they are found here; an
/// occurrence inside a region was already an application there.
fn type_app_fixups(toks: &[Token], regs: &[(usize, usize)], out: &mut Vec<(usize, Jx)>) {
    let in_region = |i: usize| regs.iter().any(|&(a, b)| i >= a && i < b);
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let is_trait = t.kind == Tk::Ident && matches!(t.text.as_str(), "Fn" | "FnMut" | "FnOnce");
        let is_fn_type = t.is_kw("fn") && i > 0 && {
            // Before `fn`, step over its qualifiers -- `unsafe`, `extern`,
            // an ABI string: `extern "C" fn (A) (B) -> C` is a function type
            // as `fn (A) (B) -> C` is (found 2026-09-28, a `qsort` callback).
            let mut k = i;
            loop {
                let Some(q) = (0..k).rev().find(|&j| !toks[j].is_comment()) else { break };
                if toks[q].is_kw("unsafe") || toks[q].is_kw("extern") || (toks[q].kind == Tk::Str && q > 0 && toks[q - 1].is_kw("extern")) {
                    k = q;
                } else {
                    break;
                }
            }
            let p = (0..k).rev().find(|&k| !toks[k].is_comment()).map(|k| &toks[k]);
            p.map_or(false, |p| {
                matches!(p.kind, Tk::Colon | Tk::Lt | Tk::Comma | Tk::Open('('))
                    || (p.kind == Tk::Punct && p.text == "->")
                    || (p.kind == Tk::Punct && (p.text == "&" || p.text == "&&"))
                    || p.is_kw("dyn")
                    || p.is_kw("impl")
                    || p.is_kw("mut")
                    || (p.kind == Tk::Eq && (0..i).rev().find(|&k| toks[k].is_kw("type")).is_some())
            })
        };
        // `FnOnce$` already carries its `()`; nothing to apply.
        let applied_to_nothing = toks.get(i + 1).map_or(false, |n| n.dollar);
        if (is_trait || is_fn_type) && !in_region(i) && !applied_to_nothing {
            // The argument run: atoms up to `->`, `+`, `>`, `,` or a closer.
            let mut args: Vec<(usize, usize)> = Vec::new();
            let mut e = i + 1;
            while e < toks.len() {
                match atom_end(toks, e, toks.len()) {
                    Some(n) if !(toks[e].kind == Tk::Punct) => {
                        args.push((e, n));
                        e = n;
                    }
                    _ => break,
                }
            }
            if !args.is_empty() {
                apply_args(toks, &args, out);
            }
            i = e.max(i + 1);
            continue;
        }
        i += 1;
    }
}

/// The fixups for a run of atoms that are the *rest* of an argument list
/// (the `, ` and `)` written by the caller): commas between the atoms,
/// each group's isolating parens dropped, each argument's inside applied.
/// Is this one line of Harsh exactly one atom -- `v[0]`, `(f s).0`,
/// `(add 10)$`, `(g a)..b`, `1..(split n)` -- so that, as an argument, it
/// needs no isolating parens? The converter asks it of what it wrote
/// (2026-12-01: no unnecessary parens either way of the round trip).
pub fn is_one_atom(src: &str) -> bool {
    let Ok(toks) = crate::lex::lex(src) else { return false };
    let toks: Vec<Token> = toks.into_iter().filter(|t| !t.is_comment()).collect();
    // `f$` is one atom once its `$` is the `()` it stands for.
    let Ok(toks) = rewrite_dollar(&toks) else { return false };
    if toks.is_empty() {
        return false;
    }
    // A range is never an atom (2026-12-02): `take (0..3)`, `drain (..=e)`.
    // A prefix and its atom are one: `fun &x`, `f -1`, `f &mut v`.
    atom_end(&toks, 0, toks.len()) == Some(toks.len())
}

pub fn args_only(toks: &[Token]) -> Vec<(usize, Jx)> {
    let mut out = Vec::new();
    let mut args: Vec<(usize, usize)> = Vec::new();
    let mut e = 0;
    while e < toks.len() {
        if toks[e].is_comment() {
            e += 1;
            continue;
        }
        match atom_end(toks, e, toks.len()) {
            // A prefixed argument after the tail's `)`: `f (P\ x = 1) &t`.
            Some(n) if toks[e].kind != Tk::Punct || prefixed_atom_end(toks, e, toks.len()).is_some() => {
                args.push((e, n));
                e = n;
            }
            _ => break,
        }
    }
    for w in args.windows(2) {
        out.push((w[1].0, Jx::Comma));
    }
    let is_unit = |a: usize, b: usize| toks[a].kind == Tk::Open('(') && b - a == 2;
    for (a, b) in &args {
        if whole_group(toks, *a, *b) && !is_unit(*a, *b) && !has_top_comma(toks, a + 1, b - 1) {
            out.push((*a, Jx::Drop));
            out.push((*b - 1, Jx::Drop));
            split_group(toks, a + 1, b - 1, &mut out);
        }
    }
    out
}

/// The argument list of a head that is not itself an expression atom (a
/// type's `Fn`, `fn`): the same list rule as `apply_region`'s.
fn apply_args(toks: &[Token], args: &[(usize, usize)], out: &mut Vec<(usize, Jx)>) {
    let is_unit = |a: usize, b: usize| toks[a].kind == Tk::Open('(') && b - a == 2;
    let single_group = args.len() == 1
        && whole_group(toks, args[0].0, args[0].1)
        && !is_unit(args[0].0, args[0].1)
        && !has_top_comma(toks, args[0].0 + 1, args[0].1 - 1);
    if !single_group {
        out.push((args[0].0, Jx::Open));
        for w in args.windows(2) {
            out.push((w[1].0, Jx::Comma));
        }
        out.push((args[args.len() - 1].1 - 1, Jx::Close));
    }
    if args.len() > 1 {
        for (a, b) in args {
            if whole_group(toks, *a, *b) && !is_unit(*a, *b) && !has_top_comma(toks, a + 1, b - 1) {
                out.push((*a, Jx::Drop));
                out.push((*b - 1, Jx::Drop));
            }
        }
    }
}

/// Optional grouping is not emitted: parens around the whole of a statement
/// or the whole of a value after `=` or `=>` enclose nothing they could bind
/// tighter than. A tuple -- a comma inside -- is a construct, kept.
fn grouping_fixups(toks: &[Token], out: &mut Vec<(usize, Jx)>) {
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment() && toks[i].kind != Tk::Semi).collect();
    if sig.is_empty() {
        return;
    }
    let mut start = 0usize;
    // After a top-level `=` or `=>`, the value.
    let mut d = 0i32;
    for (k, &i) in sig.iter().enumerate() {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Eq | Tk::FatArrow if d == 0 => start = k + 1,
            _ => {}
        }
    }
    let mut lo = start;
    let mut hi = sig.len();
    // Peeled from the outside in, so `((x))` loses both pairs.
    while lo + 1 < hi {
        let o = sig[lo];
        let c = sig[hi - 1];
        if toks[o].kind != Tk::Open('(') || toks[o].synthetic || toks[o].dollar || toks[c].kind != Tk::Close(')') {
            return;
        }
        if matching_close_idx(toks, o, c + 1) != Some(c) {
            return;
        }
        // A tuple, or the unit `()`: a construct, kept.
        if has_top_comma(toks, o + 1, c) || c == o + 1 {
            return;
        }
        out.push((o, Jx::Drop));
        out.push((c, Jx::Drop));
        lo += 1;
        hi -= 1;
    }
}

/// The index of the bracket closing the one at `i`, within `[i, end)`.
/// The argument `a..b` is one parenthesised group: its `(` closes at its end.
fn whole_group(toks: &[Token], a: usize, b: usize) -> bool {
    toks[a].kind == Tk::Open('(') && b > a + 1 && matching_close_idx(toks, a, b) == Some(b - 1)
}

fn matching_close_idx(toks: &[Token], i: usize, end: usize) -> Option<usize> {
    let mut d = 0i32;
    for k in i..end {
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

/// Where a line stands, for finding which function a bare name means: its
/// module (`first::inner`, or `` at a crate root); the blocks whose `use`
/// declarations it sees, nearest first, ending at its module's own level --
/// a module does not see its parent's `use`s, a block sees its enclosing
/// blocks'; and every `use` of the file, by block then name, as paths.
/// A block is named by the indices of the header lines that open it.
#[derive(Default, Debug, Clone)]
pub struct Scope {
    pub module: String,
    pub visible: Vec<String>,
    pub uses: std::rc::Rc<std::collections::HashMap<(String, String), String>>,
    /// The globs of each block, `use math.*` as `math`.
    pub globs: std::rc::Rc<std::collections::HashMap<String, Vec<String>>>,
}

thread_local! {
    // The module the file being transpiled is (`a::b`; `` for a crate root),
    // set by the driver around each file (`set_file_module`).
    static FILE_MODULES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Name the module the next files transpiled on this thread are; `` again
/// when done.
pub fn set_file_module(m: &str) {
    set_file_modules(&[m.to_owned()]);
}

pub(crate) fn set_file_modules(modules: &[String]) {
    FILE_MODULES.with(|f| *f.borrow_mut() = modules.to_vec());
}

/// The nearest live declaration of a local on a line: its lexical distance,
/// and the logical line whose `let` bound it -- the line whose partial it
/// holds. `None` for a value whose count Harsh never knows (a closure's
/// parameter).
#[derive(Clone, Copy)]
struct Local {
    depth: usize,
    line: Option<usize>,
}

struct ClosureBinding {
    name: String,
    body: std::ops::Range<u32>,
    indented: bool,
}

pub(crate) struct PipeLine {
    closures: Vec<ClosureBinding>,
    other_modules: Vec<String>,
    scope: Scope,
    locals: std::collections::HashMap<String, Local>,
}

impl PipeLine {
    /// A partial belongs to the specific let that produced it. A rebinding
    /// or a declaration in a sibling scope gets its own history entry.
    pub(crate) fn rewrite(
        &self,
        toks: &[Token],
        arities: &std::collections::HashMap<String, usize>,
        history: &mut Vec<Option<usize>>,
    ) -> Result<Vec<Token>, JuxtError> {
        let local = |name: &str, pos: u32| {
            if self.closures.iter().any(|b| b.name == name && b.body.contains(&pos)) {
                Some((0, None))
            } else {
                self.locals.get(name).map(|l| (l.depth, l.line.and_then(|n| history[n])))
            }
        };
        let (tokens, binding) = lower_pipes(toks, arities, &self.scope, &local)?;
        // A shared Harsh module produces one Rust file for all declaring targets.
        for other in &self.other_modules {
            let mut scope = self.scope.clone();
            scope.module.clone_from(other);
            let (alternative, bound) = lower_pipes(toks, arities, &scope, &local)?;
            if bound != binding || !alternative.iter().map(|t| &t.text).eq(tokens.iter().map(|t| &t.text)) {
                return Err(JuxtError {
                    span: toks[0].span,
                    msg: format!("this pipe needs different Rust in shared module contexts `{}` and `{other}`: use an explicit closure or a fully applied call", self.scope.module),
                });
            }
        }
        history.push(binding.and_then(|(_, arity)| arity));
        Ok(tokens)
    }
}

/// Each logical line's scope -- `lines` are (indentation, tokens) -- for a
/// file that is the module `set_file_module` named. A line opens a block
/// when the next is indented deeper; a `use` belongs to the block its line
/// stands in, so one in `main` is not seen from `other` (ChatGPT's second
/// review, 0.12.1: function-local `use`s overwrote each other).
pub(crate) fn pipe_lines(lines: &[(usize, &[Token])]) -> Vec<PipeLine> {
    let files = FILE_MODULES.with(|f| f.borrow().clone());
    let file = files.first().map(String::as_str).unwrap_or("");
    // The open blocks: (indentation of the header, its line, the `mod`'s
    // name if it is one, whether it is a function's).
    let mut open: Vec<(usize, usize, Option<String>, bool)> = Vec::new();
    let mut at = Vec::with_capacity(lines.len());
    let mut uses = std::collections::HashMap::new();
    let mut globs: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    // The local values each block binds, in order.
    let mut bound: std::collections::HashMap<String, Vec<(String, Option<usize>)>> = std::collections::HashMap::new();
    let key = |open: &[(usize, usize, Option<String>, bool)]| open.iter().map(|(_, i, _, _)| i.to_string()).collect::<Vec<_>>().join("/");
    for (n, (ind, toks)) in lines.iter().enumerate() {
        while open.last().map_or(false, |(d, _, _, _)| d >= ind) {
            open.pop();
        }
        // Only a `mod` is a module; an `impl`'s or trait's body calls a
        // free function by the module's names.
        let mut m: Vec<&str> = file.split("::").filter(|s| !s.is_empty()).collect();
        m.extend(open.iter().filter_map(|(_, _, md, _)| md.as_deref()));
        let module = m.join("::");
        // Nearest block first, out to the module's own level.
        let mut visible = Vec::new();
        for k in (0..=open.len()).rev() {
            visible.push(key(&open[..k]));
            if k > 0 && open[k - 1].2.is_some() {
                break;
            }
        }
        // The locals: the blocks out to the nearest function's body.
        let mut locals = std::collections::HashMap::new();
        for (depth, k) in (0..=open.len()).rev().enumerate() {
            if let Some(names) = bound.get(&visible[depth]) {
                for (name, line) in names.iter().rev() {
                    // Parameters enclose the function body. Its own imports
                    // can hide a parameter; a later let in the body hides those imports.
                    let parameter = k > 0 && open[k - 1].3 && Some(open[k - 1].1) == *line;
                    let local_depth = depth + usize::from(parameter);
                    locals.entry(name.clone()).or_insert(Local { depth: local_depth, line: *line });
                }
            }
            if k == 0 || open[k - 1].3 || open[k - 1].2.is_some() {
                break;
            }
        }
        let closure_params = closure_parameters(toks);
        // `use`, `pub use`, `pub(crate) use`, `pub(in a.b) use`.
        let first = toks.iter().position(|t| {
            !(t.is_kw("pub") || matches!(t.kind, Tk::Open('(') | Tk::Close(')') | Tk::Dot | Tk::Ident) && !t.is_kw("use"))
        });
        let first = first.filter(|&f| toks[f].is_kw("use") && toks[..f].first().map_or(true, |t| t.is_kw("pub")));
        if let Some(f) = first {
            let mut entries = Vec::new();
            use_entries(&toks[(f + 1)..], &mut Vec::new(), &mut entries);
            for (alias, path) in entries {
                if alias == "*" {
                    globs.entry(visible[0].clone()).or_default().push(path);
                } else {
                    uses.insert((visible[0].clone(), alias), path);
                }
            }
        }
        // `let NAME`, `let (a, b)`: the names before the `=` or the type.
        if toks.first().map_or(false, |t| t.is_kw("let")) {
            let names = toks[1..]
                .iter()
                .take_while(|t| t.kind != Tk::Eq && t.kind != Tk::Colon)
                .filter(|t| t.kind == Tk::Ident && !t.is_kw("mut") && !t.is_kw("ref"))
                .map(|t| (t.text.clone(), Some(n)));
            bound.entry(visible[0].clone()).or_default().extend(names);
        }
        if lines.get(n + 1).map_or(false, |(next, _)| next > ind) {
            // `mod m`, `pub mod m`, `pub(crate) mod m`.
            let is_mod = toks.iter().position(|t| t.is_kw("mod")).map_or(false, |k| {
                toks[..k].iter().all(|t| t.is_kw("pub") || matches!(t.kind, Tk::Open('(') | Tk::Close(')') | Tk::Dot | Tk::Ident) && !t.is_kw("fn"))
            });
            let name = if is_mod { scope_opened(toks, 0) } else { None };
            let head = after_modifiers(toks, 0);
            let fk = toks.get(head).filter(|t| t.is_kw("fn")).map(|_| head);
            open.push((*ind, n, name, fk.is_some()));
            // A function's parameters are its body's locals: each name
            // followed by its type, `x: i32`, `(x: i32)`, `self`.
            if let Some(fk) = fk {
                let params = toks[(fk + 2).min(toks.len())..]
                    .windows(2)
                    .filter(|w| w[0].kind == Tk::Ident && (w[1].kind == Tk::Colon || w[0].text == "self"))
                    .map(|w| (w[0].text.clone(), Some(n)))
                    .collect::<Vec<_>>();
                bound.entry(key(&open)).or_default().extend(params);
            }
            if closure_params.iter().any(|c| c.indented) {
                bound.entry(key(&open)).or_default().extend(closure_params.iter().filter(|c| c.indented).map(|c| (c.name.clone(), None)));
            }
        }
        let suffix = module.strip_prefix(file).unwrap_or(&module).trim_start_matches("::");
        let other_modules = files.iter().skip(1).map(|owner| {
            [owner.as_str(), suffix].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("::")
        }).collect();
        at.push((module, visible, locals, closure_params, other_modules));
    }
    let uses = std::rc::Rc::new(uses);
    let globs = std::rc::Rc::new(globs);
    at.into_iter()
        .map(|(module, visible, locals, closures, other_modules)| PipeLine {
            closures, other_modules,
            scope: Scope { module, visible, uses: uses.clone(), globs: globs.clone() },
            locals,
        })
        .collect()
}

/// The names a line's closures bind: each `|a, b: T|` head's parameters,
/// `mut` and `ref` left out, types skipped. A `|` starts a closure where an
/// operand cannot end before it (a line's start, after `(`, `,`, `=`, an
/// operator, `move`, `return`); otherwise it is bit-or.
fn closure_parameters(toks: &[Token]) -> Vec<ClosureBinding> {
    if !toks.iter().any(|t| t.text == "|") { return Vec::new(); }
    let owned: Vec<Token> = toks.iter().filter(|t| !t.is_comment()).cloned().collect();
    let mut heads = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < owned.len() {
        let t = &owned[i];
        let starts = t.kind == Tk::Punct && t.text == "|" && {
            match i.checked_sub(1).map(|k| &owned[k]) {
                None => true,
                Some(p) => match p.kind {
                    Tk::Ident => p.is_kw("move") || p.is_kw("return") || p.is_kw("in"),
                    Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::Close(_) => false,
                    _ => true,
                },
            }
        };
        if !starts {
            i += 1;
            continue;
        }
        let Some(end) = closure_params_end(&owned, i, owned.len()) else {
            i += 1;
            continue;
        };
        heads.insert(i, end);
        i = end;
    }
    let mut names = Vec::new();
    for (&i, &end) in &heads {
        // A closure body ends at the enclosing argument/tuple boundary.
        // Commas in a nested closure's parameter list belong to that head.
        let mut depth = 0;
        let mut limit = u32::MAX;
        let mut j = end;
        while j < owned.len() {
            if let Some(&after) = heads.get(&j) { j = after; continue; }
            let t = &owned[j];
            match t.kind {
                Tk::Close(_) | Tk::Comma | Tk::Semi if depth == 0 => { limit = t.span.lo; break; }
                Tk::Open(_) => depth += 1,
                Tk::Close(_) => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        let body = owned[end - 1].span.hi..limit;
        let indented = limit == u32::MAX && (end == owned.len() || owned.last().is_some_and(|t| t.kind == Tk::Colon));
        // Between the bars: a name is a parameter unless it is in a type,
        // which runs from a `:` to the next comma at depth 0.
        let mut d = 0i32;
        let mut in_type = false;
        for t in &owned[(i + 1)..(end - 1)] {
            match t.kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Colon if d == 0 => in_type = true,
                Tk::Comma if d == 0 => in_type = false,
                Tk::Ident if !in_type && !t.is_kw("mut") && !t.is_kw("ref") => names.push(ClosureBinding { name: t.text.clone(), body: body.clone(), indented }),
                _ => {}
            }
        }
    }
    names
}

/// The names a `use` declaration brings in, as (name, path): `first.scale`,
/// `first.scale as sc`, `first.{scale, other}`; a glob, `math.*`, as
/// (`*`, `math`). Returns how many tokens it read.
fn use_entries(toks: &[Token], prefix: &mut Vec<String>, out: &mut Vec<(String, String)>) -> usize {
    let base = prefix.len();
    let mut alias: Option<String> = None;
    let mut glob = false;
    let finish = |prefix: &mut Vec<String>, alias: &mut Option<String>, glob: &mut bool, out: &mut Vec<(String, String)>| {
        if *glob {
            // A glob is recorded as `*`, the path it opens.
            if !prefix.is_empty() {
                out.push(("*".to_string(), prefix.join("::")));
            }
        } else if prefix.len() > base && prefix.last().map_or(false, |l| l != "self") {
            let name = alias.take().unwrap_or_else(|| prefix.last().unwrap().clone());
            out.push((name, prefix.join("::")));
        }
        prefix.truncate(base);
        *alias = None;
        *glob = false;
    };
    let mut j = 0;
    while j < toks.len() {
        let t = &toks[j];
        if t.is_comment() {
            j += 1;
            continue;
        }
        if t.is_kw("as") {
            if let Some(n) = toks.get(j + 1) {
                alias = Some(n.text.clone());
                j += 1;
            }
        } else if t.kind == Tk::Ident {
            prefix.push(t.text.clone());
        } else if t.kind == Tk::Open('{') {
            j += 1 + use_entries(&toks[(j + 1)..], prefix, out);
            prefix.truncate(base);
            alias = None;
            continue;
        } else if t.kind == Tk::Close('}') {
            finish(prefix, &mut alias, &mut glob, out);
            return j + 1;
        } else if t.kind == Tk::Comma {
            finish(prefix, &mut alias, &mut glob, out);
        } else if t.text == "*" {
            glob = true;
        }
        j += 1;
    }
    finish(prefix, &mut alias, &mut glob, out);
    j
}

/// How a pipe asks about a bare name: `Some((depth, count))` for a local value
/// that many blocks out, `count` the partial it holds if any.
type LocalLookup<'a> = dyn Fn(&str, u32) -> Option<(usize, Option<usize>)> + 'a;

/// The pipes. `|>` fills a function's parameters from the left, `<|` from
/// the right; when the count reaches the arity the closure disappears and it
/// is a call, and when it falls short the rest is deferred as one flat
/// closure:
///
/// ```text
/// 3 |> sub            ->  move |__hrs1, __hrs2| sub 3 __hrs1 __hrs2    (sub has three parameters)
/// 3 5 |> sub          ->  move |__hrs1| sub 3 5 __hrs1
/// 3 5 10 |> sub       ->  sub 3 5 10
/// sub <| 3            ->  move |__hrs1, __hrs2| sub __hrs1 __hrs2 3
/// 1 |> sub <| 3       ->  move |__hrs1| sub 1 __hrs1 3
/// x |> f |> g         ->  g (f x)
/// f <| g <| x         ->  f (g x)
/// ```
///
/// Rules, each a brick:
/// - Left of `|>` is a sequence of atoms, all arguments; right of `<|` too.
///   To pipe the *result* of an application, isolate it: `(f a) |> g`.
/// - The function is one atom. `a |> f <| b` is one application: `a` from
///   the left, `b` from the right.
/// - `|>` is left-associative, `<|` right-associative; a chained result is
///   one value and is wrapped in synthetic parens.
/// - Arity comes from a `fn` declared in the project or from a partial bound
///   by `let`. Unknown arity: the atoms given are taken as all of them and it
///   is a plain call, so pipes into std and crate functions keep working;
///   rustc reports a wrong count. Too many for a known arity is an error here.
///
/// This runs on each logical line before juxtaposition (`PipeLine::rewrite`,
/// called by the layout), which then wraps the emitted runs into calls; the
/// source map and the separator rules never see a pipe. In the transpiler
/// the arity table is read here and nowhere else; `columns.rs` reads it too,
/// for the cursor only (GOVERNANCE, 2026-10-12). It returns the line's
/// tokens and, for a `let NAME = …` line, the name and the count of the
/// partial it binds.
fn lower_pipes(
    toks: &[Token],
    arities: &std::collections::HashMap<String, usize>,
    scope: &Scope,
    local: &LocalLookup<'_>,
) -> Result<(Vec<Token>, Option<(String, Option<usize>)>), JuxtError> {
    // A macro definition's body is token soup, and `$` is its metavariable sigil.
    if toks.iter().any(|t| t.is_kw("macro_rules")) {
        return Ok((toks.to_vec(), None));
    }
    // `let NAME = ...` binds whatever partial the line produces.
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].is_comment()).collect();
    let bound: Option<String> = if sig.len() >= 4
        && toks[sig[0]].is_kw("let")
        && toks[sig[1]].kind == Tk::Ident
        && toks[sig[2]].kind == Tk::Eq
    {
        Some(toks[sig[1]].text.clone())
    } else {
        None
    };
    let mut cx = Pipes { arities, local, last_remaining: None, group_arity: None, scope };
    let mut out = Vec::with_capacity(toks.len());
    cx.range(toks, 0, toks.len(), &mut out)?;
    Ok((out, bound.map(|name| (name, cx.last_remaining))))
}

struct Pipes<'a> {
    arities: &'a std::collections::HashMap<String, usize>,
    local: &'a LocalLookup<'a>,
    /// Remaining arity of the last partial emitted at the top level of this
    /// line, so a `let` can bind it.
    last_remaining: Option<usize>,
    /// Arity of the callee just parsed by `callee_and_back` when it was a
    /// parenthesised partial.
    group_arity: Option<usize>,
    scope: &'a Scope,
}

/// Every module that needs to see a path segment. Following a re-export
/// adds its declaring module to the viewers of the exported name. The
/// preceding segments in the declaration are looked up only by that module.
struct PathViewer<'a> {
    module: &'a [String],
    outer: Option<&'a PathViewer<'a>>,
}

impl PathViewer<'_> {
    fn can_see(&self, owner: &[String], within: usize) -> bool {
        visible_from(owner, within, self.module) && self.outer.map_or(true, |v| v.can_see(owner, within))
    }
}

/// One side of a pipe, rendered: a list of atoms, or one wrapped value.
enum Side {
    Atoms(Vec<Vec<Token>>),
    Value(Vec<Token>),
}

impl Side {
    fn into_atoms(self, at: Span, line: usize) -> Vec<Vec<Token>> {
        match self {
            Side::Atoms(a) => a,
            Side::Value(v) => {
                let mut w = vec![paren(Tk::Open('('), "(", at, line)];
                w.extend(v);
                w.push(paren(Tk::Close(')'), ")", at, line));
                vec![w]
            }
        }
    }
}

fn paren(kind: Tk, text: &str, at: Span, line: usize) -> Token {
    Token {
        ctx: 0,
        kind,
        span: Span { lo: at.lo, hi: at.lo },
        text: text.to_string(),
        line_start: None,
        line,
        synthetic: true,
        dollar: false,
        tilde: false,
    }
}

/// Index of the first / last pipe of each kind at bracket depth zero.
fn find_pipe(toks: &[Token], from: usize, to: usize, kind: Tk, last: bool) -> Option<usize> {
    let mut d = 0i32;
    let mut found = None;
    for i in from..to {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            ref k if d == 0 && *k == kind => {
                found = Some(i);
                if !last {
                    return found;
                }
            }
            _ => {}
        }
    }
    found
}

/// Where the expression containing `at` begins: after the nearest preceding
/// binding, separator or keyword. `let a = merge <| f` has `merge` as the
/// operand, not `let a = merge`.
fn expr_lo(toks: &[Token], from: usize, at: usize) -> usize {
    let mut d = 0i32;
    let mut lo = from;
    for i in from..at {
        match toks[i].kind {
            Tk::Open(_) => d += 1,
            Tk::Close(_) => d -= 1,
            Tk::Eq | Tk::Comma | Tk::Semi | Tk::FatArrow | Tk::Colon if d == 0 => lo = i + 1,
            Tk::Ident if d == 0 && NOT_CALLABLE.contains(&toks[i].text.as_str()) => lo = i + 1,
            _ => {}
        }
    }
    lo
}

impl<'a> Pipes<'a> {
    /// The arity of the function a pipe's callee names (0.12.1): `Some` when
    /// the name is proven to be one of the project's functions, `None` when
    /// Harsh cannot know -- a local value, a function from outside, a method
    /// -- and the atoms given are the whole call, as for any unknown
    /// function; an error when two globs bring in different functions of
    /// the name. The binding comes first, then its arity: the name is looked
    /// up as Rust looks it up, and only a declaration it reaches lends a
    /// count (ChatGPT's four reviews of 0.12.0 and 0.12.1 found a guess, an
    /// import overlooked, a path's ending and a project-wide name each lend
    /// the wrong one).
    ///
    /// Walk blocks from the call outwards. In each block, a visible local
    /// precedes that block's imports; the module's own items precede its globs.
    /// Only a bare callee can name a local value. Each import's path is read
    /// in the scope that declares it.
    fn arity_of(&self, callee: &[Token]) -> Result<Option<usize>, String> {
        let mut sig: Vec<&Token> = callee.iter().filter(|t| !t.is_comment()).collect();
        if let Some(k) = (1..sig.len()).find(|&k| sig[k - 1].kind == Tk::Dot && sig[k].kind == Tk::Lt) {
            sig.truncate(k - 1);
        }
        let is_path = sig.len() % 2 == 1
            && sig.iter().enumerate().all(|(n, t)| t.kind == if n % 2 == 0 { Tk::Ident } else { Tk::Dot });
        if !is_path {
            return Ok(None);
        }
        let segs: Vec<&str> = sig.iter().step_by(2).map(|t| t.text.as_str()).collect();
        let local = if segs.len() == 1 { (self.local)(segs[0], sig[0].span.lo) } else { None };
        let visible = &self.scope.visible;
        for (depth, block) in visible.iter().enumerate() {
            if let Some((local_depth, arity)) = local {
                if local_depth == depth {
                    return Ok(arity);
                }
            }
            if let Some(target) = self.scope.uses.get(&(block.clone(), segs[0].to_string())) {
                return Ok(self.import_arity(target, &segs[1..], &visible[depth..], false));
            }
            if depth + 1 == visible.len() {
                if let Some(a) = self.by_path(&segs) {
                    return Ok(Some(a));
                }
            }
            if let Some(globs) = self.scope.globs.get(block) {
                if let Some(a) = self.through_globs(globs, &segs, &visible[depth..])? {
                    return Ok(Some(a));
                }
            }
        }
        Ok(None)
    }

    /// Follow an import's leading aliases starting at the declaring block.
    /// Once an outer alias is followed, names local to the caller cannot
    /// redirect its target. Cyclic imports have no known project arity.
    fn import_arity(&self, target: &str, suffix: &[&str], mut visible: &[String], glob: bool) -> Option<usize> {
        let mut path: Vec<&str> = target.split("::").collect();
        let mut seen = std::collections::HashSet::new();
        loop {
            let head = path[0];
            let binding = visible.iter().enumerate().find_map(|(depth, block)| {
                self.scope.uses.get(&(block.clone(), head.to_string())).map(|next| (depth, block, next))
            });
            let Some((depth, block, next)) = binding else { break };
            if !seen.insert((block, head)) {
                return None;
            }
            path.splice(..1, next.split("::"));
            visible = &visible[depth..];
        }
        path.extend_from_slice(suffix);
        self.find(&path, glob)
    }

    /// Candidate functions brought in by the globs of this block.
    fn through_globs(&self, globs: &[String], segs: &[&str], visible: &[String]) -> Result<Option<usize>, String> {
        let mut found: Vec<(String, usize)> = Vec::new();
        for g in globs {
            if let Some(a) = self.import_arity(g, segs, visible, true) {
                found.push((format!("{}.{}", g.replace("::", "."), segs.join(".")), a));
            }
        }
        match found.first() {
            None => Ok(None),
            Some((_, a)) if found.iter().all(|(_, b)| b == a) => Ok(Some(*a)),
            Some((first, _)) => {
                let list = found.iter().map(|(p, a)| format!("`{p}` takes {a}")).collect::<Vec<_>>().join(", ");
                Err(format!(
                    "`{}` comes in through two globs with different numbers of parameters ({list}), and this pipe can't tell which it calls: name it by its path, `{first}`",
                    segs.join(".")
                ))
            }
        }
    }

    /// The arity of the function a path names, read as Rust reads a path:
    /// `crate.…` from the root, `self.…` and `super.…` from the line's
    /// module, any other path from the line's module. A path that names
    /// nothing there is unknown -- an outside crate's, as likely as not.
    /// Until ChatGPT's third review (0.12.1) any project function whose path
    /// merely ended the same way was taken, so an unused
    /// `spare.vendor.stats.max` lent its arity to the `vendor` crate's
    /// `vendor.stats.max`; and before that a path's last name alone lent one.
    fn by_path(&self, segs: &[&str]) -> Option<usize> {
        self.find(segs, false)
    }

    /// `by_path`, the path brought in by a glob when `glob`: then the
    /// function must be visible from the line's module, as Rust's glob
    /// brings in only what it can see (0.13).
    fn find(&self, segs: &[&str], glob: bool) -> Option<usize> {
        let module: Vec<String> = self.scope.module.split("::").filter(|s| !s.is_empty()).map(String::from).collect();
        let abs = self.absolute(&module, segs)?;
        let viewer = PathViewer { module: &module, outer: None };
        let viewers = vec![&viewer; abs.len()];
        self.resolve(abs, &viewers, glob, 0)
    }

    /// The path `segs`, read in `module`, from the crate root: `crate.…`
    /// from its root, `self.…` and `super.…` from `module`, the library's
    /// own name from the library's root (in a binary, 0.13), anything else
    /// from `module`. `None` for the standard library, never the project.
    fn absolute(&self, module: &[String], segs: &[&str]) -> Option<Vec<String>> {
        if matches!(segs.first(), Some(&"std") | Some(&"core") | Some(&"alloc")) {
            return None;
        }
        // A binary beside a library is a crate of its own (0.13): its root is
        // `#name`, and it reaches the library by the library's name.
        let bin_root: Vec<String> = module.iter().take(1).filter(|m| m.starts_with('#')).cloned().collect();
        let mut base: Vec<String> = module.to_vec();
        let mut rest = segs;
        match rest.first() {
            Some(&"crate") => {
                base = bin_root;
                rest = &rest[1..];
            }
            Some(&"self") => rest = &rest[1..],
            Some(name) if !bin_root.is_empty() && self.arities.contains_key(&format!("%{name}")) => {
                base.clear();
                rest = &rest[1..];
            }
            _ => {
                while rest.first() == Some(&"super") {
                    base.pop();
                    rest = &rest[1..];
                }
            }
        }
        if rest.is_empty() {
            return None;
        }
        base.extend(rest.iter().map(|s| s.to_string()));
        Some(base)
    }

    /// The arity of the function at `abs`, a path from the crate root, seen
    /// from the viewer of each segment. A path that names no function may run through a
    /// module's `use` -- a re-export, `pub use inner.scale` in `api` makes
    /// `api.scale` -- or its globs: each step is followed from the module
    /// that declares it, if its viewers may see it (0.13; until then a
    /// re-export was unknown). Globs reaching two arities are unknown here
    /// (rustc names the ambiguity); a cycle is unknown.
    fn resolve(&self, abs: Vec<String>, viewers: &[&PathViewer<'_>], check_items: bool, guard: usize) -> Option<usize> {
        if guard > 16 || matches!(abs.first().map(String::as_str), Some("std") | Some("core") | Some("alloc")) {
            return None;
        }
        if check_items {
            for (n, viewer) in viewers.iter().enumerate() {
                let key = format!("@::{}", abs[..=n].join("::"));
                if let Some(&visibility) = self.arities.get(&key) {
                    if !viewer.can_see(&abs[..n], visibility) { return None; }
                }
            }
        }
        let key = format!("::{}", abs.join("::"));
        if let Some(&a) = self.arities.get(&key) {
            return Some(a);
        }
        // The last name first, then each module on the way.
        for k in (1..=abs.len()).rev() {
            let module = &abs[..(k - 1)];
            let at = format!("::{}", module.join("::"));
            let rest = &abs[k..];
            let declaration = PathViewer { module, outer: None };
            let member = PathViewer { module, outer: Some(viewers[k - 1]) };
            for (path, within) in self.imports(&at, &abs[k - 1]) {
                if !viewers[k - 1].can_see(module, within) {
                    continue;
                }
                let segs: Vec<&str> = path.split("::").collect();
                if let Some(mut target) = self.absolute(module, &segs) {
                    let mut next = vec![&declaration; target.len() - 1];
                    next.push(&member);
                    next.extend_from_slice(&viewers[k..]);
                    target.extend_from_slice(rest);
                    return self.resolve(target, &next, true, guard + 1);
                }
            }
            let mut found: Vec<usize> = Vec::new();
            for (path, within) in self.imports(&at, "*") {
                if !viewers[k - 1].can_see(module, within) {
                    continue;
                }
                let segs: Vec<&str> = path.split("::").collect();
                if let Some(mut target) = self.absolute(module, &segs) {
                    let mut next = vec![&declaration; target.len()];
                    next.push(&member);
                    next.extend_from_slice(&viewers[k..]);
                    target.push(abs[k - 1].clone());
                    target.extend_from_slice(rest);
                    found.extend(self.resolve(target, &next, true, guard + 1));
                }
            }
            if let Some(&a) = found.first() {
                return found.iter().all(|&b| b == a).then_some(a);
            }
        }
        None
    }

    /// The `use`s of the module at `at` (`::a::b`) bringing in `name`
    /// (`*` for its globs): each path, and how far it is visible.
    fn imports(&self, at: &str, name: &str) -> Vec<(String, usize)> {
        let head = format!(">{at}|{name}");
        if !self.arities.contains_key(&head) {
            return Vec::new();
        }
        let head = format!("{head}|");
        let mut out: Vec<(String, usize)> = self
            .arities
            .keys()
            .filter_map(|k| k.strip_prefix(&head))
            .filter_map(|r| r.rsplit_once('|'))
            .filter_map(|(p, w)| Some((p.to_string(), w.parse().ok()?)))
            .collect();
        out.sort();
        out
    }

    /// Copy `from..to` to `out`, rewriting every pipe expression in it.
    fn range(&mut self, toks: &[Token], from: usize, to: usize, out: &mut Vec<Token>) -> Result<(), JuxtError> {
        let has_pipe = find_pipe(toks, from, to, Tk::PipeFwd, false).is_some()
            || find_pipe(toks, from, to, Tk::PipeBack, false).is_some();
        if !has_pipe {
            return self.groups(toks, from, to, out);
        }
        // The pipe expression starts after the last binding/separator before
        // the first pipe; what precedes it is copied through.
        let first = find_pipe(toks, from, to, Tk::PipeFwd, false)
            .into_iter()
            .chain(find_pipe(toks, from, to, Tk::PipeBack, false))
            .min()
            .unwrap();
        let lo = expr_lo(toks, from, first);
        for i in from..lo {
            out.push(toks[i].clone());
        }
        // A top-level pipe expression runs to the next separator at depth 0.
        let mut hi = to;
        let mut d = 0i32;
        for i in lo..to {
            match toks[i].kind {
                Tk::Open(_) => d += 1,
                Tk::Close(_) => d -= 1,
                Tk::Comma | Tk::Semi if d == 0 => {
                    hi = i;
                    break;
                }
                _ => {}
            }
        }
        let side = self.expr(toks, lo, hi, true)?;
        match side {
            Side::Value(v) => out.extend(v),
            Side::Atoms(a) => out.extend(a.into_iter().flatten()),
        }
        if hi < to {
            self.range(toks, hi, to, out)?;
        }
        Ok(())
    }

    /// Copy tokens, recursing into bracketed groups so pipes inside them are
    /// rewritten too.
    fn groups(&mut self, toks: &[Token], from: usize, to: usize, out: &mut Vec<Token>) -> Result<(), JuxtError> {
        let mut i = from;
        while i < to {
            if matches!(toks[i].kind, Tk::Open(_)) {
                let mut d = 0i32;
                let mut j = i;
                while j < to {
                    match toks[j].kind {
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
                if j < to {
                    out.push(toks[i].clone());
                    let saved = self.last_remaining.take();
                    self.range(toks, i + 1, j, out)?;
                    // A partial inside brackets is not what the line binds.
                    self.last_remaining = saved;
                    out.push(toks[j].clone());
                    i = j + 1;
                    continue;
                }
            }
            out.push(toks[i].clone());
            i += 1;
        }
        Ok(())
    }

    /// A pipe expression over `from..to`. `top` says whether a partial made
    /// here is the line's value, bindable by `let`.
    fn expr(&mut self, toks: &[Token], from: usize, to: usize, top: bool) -> Result<Side, JuxtError> {
        // `|>` is left-associative: split at the rightmost.
        if let Some(p) = find_pipe(toks, from, to, Tk::PipeFwd, true) {
            if p == from {
                return Err(JuxtError { msg: "`|>` needs a value on the left".into(), span: toks[p].span });
            }
            let left = self.expr(toks, from, p, false)?.into_atoms(toks[from].span, toks[p].line);
            // Right: one function atom, optionally `<|` and its arguments.
            let (callee, right) = self.callee_and_back(toks, p + 1, to, toks[p].span)?;
            return self.apply(toks, callee, left, right, toks[p].span, toks[p].line, top);
        }
        // `<|` alone: the function is everything before it, one atom.
        if let Some(p) = find_pipe(toks, from, to, Tk::PipeBack, false) {
            let (callee, right) = self.callee_and_back(toks, from, to, toks[p].span)?;
            return self.apply(toks, callee, Vec::new(), right, toks[p].span, toks[p].line, top);
        }
        Ok(Side::Atoms(self.atoms(toks, from, to)?))
    }

    /// `f` or `f <| args...` in `from..to`.
    fn callee_and_back(&mut self, toks: &[Token], from: usize, to: usize, at: Span) -> Result<(Vec<Token>, Vec<Vec<Token>>), JuxtError> {
        let mut i = from;
        while i < to && toks[i].is_comment() {
            i += 1;
        }
        let Some(e) = atom_end(toks, i, to).filter(|_| i < to) else {
            return Err(JuxtError { msg: "a pipe needs a function: one atom".into(), span: at });
        };
        let mut callee: Vec<Token> = Vec::new();
        // Pipes inside the callee's own brackets are rewritten too. A group
        // that is itself a partial, `(3 |> sub)`, has a known arity: what the
        // inner partial left open.
        let mut group_arity = None;
        if toks[i].kind == Tk::Open('(') && e >= i + 2 {
            let saved = self.last_remaining.take();
            callee.push(toks[i].clone());
            self.range(toks, i + 1, e - 1, &mut callee)?;
            callee.push(toks[e - 1].clone());
            group_arity = self.last_remaining.take();
            self.last_remaining = saved;
        } else {
            self.groups(toks, i, e, &mut callee)?;
        }
        self.group_arity = group_arity;
        let mut k = e;
        while k < to && toks[k].is_comment() {
            k += 1;
        }
        if k >= to {
            return Ok((callee, Vec::new()));
        }
        if toks[k].kind != Tk::PipeBack {
            return Err(JuxtError {
                msg: "after a pipe's function only `<|` may follow; to pipe into an application, isolate it: `x |> (f a)`".into(),
                span: toks[k].span,
            });
        }
        if k + 1 >= to {
            return Err(JuxtError { msg: "`<|` needs an argument on the right".into(), span: toks[k].span });
        }
        let right = self.expr(toks, k + 1, to, false)?.into_atoms(toks[k + 1].span, toks[k].line);
        Ok((callee, right))
    }

    /// Consecutive atoms over `from..to`; anything else is an error.
    fn atoms(&mut self, toks: &[Token], from: usize, to: usize) -> Result<Vec<Vec<Token>>, JuxtError> {
        let mut i = from;
        let mut out = Vec::new();
        while i < to {
            if toks[i].is_comment() {
                i += 1;
                continue;
            }
            let Some(e) = atom_end(toks, i, to) else {
                return Err(JuxtError {
                    msg: "a pipe's arguments are atoms; isolate an expression in parentheses".into(),
                    span: toks[i].span,
                });
            };
            let mut a = Vec::new();
            self.groups(toks, i, e, &mut a)?;
            out.push(a);
            i = e;
        }
        if out.is_empty() {
            return Err(JuxtError { msg: "a pipe needs at least one argument".into(), span: toks[from.min(toks.len() - 1)].span });
        }
        Ok(out)
    }

    /// Apply `callee` to `left ++ holes ++ right`, as a call when the count
    /// meets the arity, as a closure when it falls short.
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        toks: &[Token],
        callee: Vec<Token>,
        left: Vec<Vec<Token>>,
        right: Vec<Vec<Token>>,
        at: Span,
        line: usize,
        top: bool,
    ) -> Result<Side, JuxtError> {
        let _ = toks;
        let name: String = callee.iter().filter(|t| !t.synthetic).map(|t| t.text.as_str()).collect::<Vec<_>>().join("");
        let arity = match self.group_arity.take() {
            Some(a) => Some(a),
            None => self.arity_of(&callee).map_err(|msg| JuxtError { msg, span: at })?,
        };
        let supplied = left.len() + right.len();
        let holes = match arity {
            Some(a) if supplied > a => {
                return Err(JuxtError {
                    msg: format!("`{name}` takes {a} parameter(s) and {supplied} were piped in"),
                    span: at,
                });
            }
            Some(a) => a - supplied,
            None => 0,
        };
        // The pieces leave source order, so the emitter must not copy the
        // whitespace that preceded each of them: the first token of every
        // piece is marked synthetic (its span still maps), and the tokens
        // inside a piece keep their own gaps.
        let mut callee = callee;
        let mut left = left;
        let mut right = right;
        if let Some(t) = callee.first_mut() {
            t.synthetic = true;
        }
        for a in left.iter_mut().chain(right.iter_mut()) {
            if let Some(t) = a.first_mut() {
                t.synthetic = true;
            }
        }
        let mut v: Vec<Token> = Vec::new();
        if holes > 0 {
            let params: Vec<String> = (1..=holes).map(|p| format!("__hrs{p}")).collect();
            v.push(Token {
                ctx: 0,
                kind: Tk::Punct,
                span: Span { lo: at.lo, hi: at.lo },
                text: format!("move |{}| ", params.join(", ")),
                line_start: None,
                line,
                synthetic: true,
                dollar: false,
                tilde: false,
            });
            v.extend(callee);
            v.extend(left.into_iter().flatten());
            let end_at = v.last().map(|t| t.span).unwrap_or(at);
            for p in params {
                v.push(Token {
                    ctx: 0,
                    kind: Tk::Ident,
                    span: Span { lo: end_at.hi, hi: end_at.hi },
                    text: p,
                    line_start: None,
                    line,
                    synthetic: true,
                    dollar: false,
                    tilde: false,
                });
            }
            v.extend(right.into_iter().flatten());
            if top {
                self.last_remaining = Some(holes);
            }
        } else {
            v.extend(callee);
            v.extend(left.into_iter().flatten());
            v.extend(right.into_iter().flatten());
            if top {
                self.last_remaining = None;
            }
        }
        Ok(Side::Value(v))
    }
}

// The constructors the files being transpiled declare -- every `struct` and
// every enum variant -- beside the prelude's `Some`, `Ok`, `Err`. Filled by
// `collect_arities`, which reads each file's declarations before
// juxtaposition; read by `is_constructor_head`. A name is a constructor
// because it is declared one, never because of its case (the user,
// 2026-10-05: Rust does not care how a name is spelt). A transpilation
// starts it afresh (`reset_constructors`).
//
// One table per thread (0.8.2): a transpilation runs on one thread, and
// with one table for the whole process two transpilations at once -- tests
// run in parallel, a language server -- reset and filled each other's, so a
// declared constructor could be forgotten mid-file and `Wrap &x` read as a
// bit-and (found as a test failing once in 300 runs).
thread_local! {
    static CONSTRUCTORS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn is_declared_constructor(name: &str) -> bool {
    CONSTRUCTORS.with(|c| c.borrow().iter().any(|n| n == name))
}

/// Forget the constructors recorded so far: a transpilation reads its own
/// files' declarations, never another's (the table only grew, and a name one
/// file declared leaked into the next, 2026-10-06).
pub fn reset_constructors() {
    CONSTRUCTORS.with(|c| c.borrow_mut().clear());
}

/// The constructors `toks` declare: `struct Name`, and each variant of
/// `enum Name`. A variant is the first name of a line one level under the
/// `enum` -- never a deeper line, which holds a record variant's fields
/// (Docreview's H13: the fields `first`, `messages` … were taken for
/// constructors, and `first & 0x7f` became `first(&0x7f)`) -- or, declared
/// inline, `enum Shape\ Empty, Circle f64, (Named\ name: String)`, the first
/// name of each entry after the `\`.
pub fn declared_constructors(toks: &[Token]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i + 1 < toks.len() {
        if toks[i].is_kw("struct") && toks[i + 1].kind == Tk::Ident {
            found.push(toks[i + 1].text.clone());
        }
        if toks[i].is_kw("enum") && toks[i + 1].kind == Tk::Ident {
            let ind = (0..=i).rev().find_map(|k| toks[k].line_start).unwrap_or(0);
            // The header line: an inline list of variants after a `\`.
            let mut k = i + 2;
            let mut depth = 0i32;
            let mut entry_start = false;
            while k < toks.len() && toks[k].line_start.is_none() {
                match &toks[k].kind {
                    Tk::Open(_) => depth += 1,
                    Tk::Close(_) => depth -= 1,
                    Tk::Backslash if depth == 0 && !entry_start => entry_start = true,
                    Tk::Comma if depth == 0 => entry_start = true,
                    // `(Named\ name: String)`, a record variant isolated in
                    // the list, gives the first name inside its paren.
                    Tk::Ident if entry_start => {
                        found.push(toks[k].text.clone());
                        entry_start = false;
                    }
                    _ => {}
                }
                k += 1;
            }
            // The body beneath: the variants' level is the first deeper line's.
            let mut level: Option<usize> = None;
            while k < toks.len() {
                if let Some(li) = toks[k].line_start {
                    if li <= ind {
                        break;
                    }
                    let lv = *level.get_or_insert(li);
                    if li == lv && toks[k].kind == Tk::Ident && !toks[k].is_comment() {
                        found.push(toks[k].text.clone());
                    }
                }
                k += 1;
            }
            i = k;
            continue;
        }
        i += 1;
    }
    found
}

/// Record the constructors `toks` declare, beside those of the transpilation's
/// other files.
fn collect_constructors(toks: &[Token]) {
    let found = declared_constructors(toks);
    CONSTRUCTORS.with(|c| {
        let mut c = c.borrow_mut();
        for f in found {
            if !c.contains(&f) {
                c.push(f);
            }
        }
    });
}

/// Parameter counts of every `fn` in a token stream, by name. Arity is the
/// number of parameters, whichever of Harsh's declaration forms was used.
/// The stream is a crate's root file; `collect_arities_in` names the module
/// a file is.
pub fn collect_arities(toks: &[Token]) -> std::collections::HashMap<String, usize> {
    collect_arities_in(toks, "")
}

// The arity table holds three kinds of key (0.12.1, after ChatGPT's review
// of 0.12.0 found two `scale`s, in two modules, overwriting each other):
//   `::first::scale` -- the function by its path from the crate root, an
//                       `impl`'s or trait's type counting as a segment;
//   `scale`          -- by its bare name, when every `scale` in the project
//                       has the same arity;
//   `?scale`         -- when they don't.
// A pipe reads only the paths (`Pipes::arity_of`): a bare key says nothing
// of which declaration a name reaches. The bare keys are for the layout's
// other reader, `columns.rs`, placing the cursor.

/// A fingerprint of what the project's files know of each other: every
/// function's arity and every declared constructor, in a fixed order.
pub fn project_fingerprint(arities: &std::collections::HashMap<String, usize>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut a: Vec<_> = arities.iter().collect();
    a.sort();
    a.hash(&mut h);
    let mut c = CONSTRUCTORS.with(|c| c.borrow().clone());
    c.sort();
    c.hash(&mut h);
    h.finish()
}

/// Record `name`'s arity under its bare name, or mark the name ambiguous.
fn note_bare(m: &mut std::collections::HashMap<String, usize>, name: &str, n: usize) {
    let amb = format!("?{name}");
    if m.contains_key(&amb) {
        return;
    }
    match m.get(name) {
        Some(&a) if a != n => {
            m.remove(name);
            m.insert(amb, 0);
        }
        Some(_) => {}
        None => {
            m.insert(name.to_string(), n);
        }
    }
}

/// Merge one file's arities into the project's, keeping the bare names
/// honest: a name two files declare with different arities is ambiguous.
pub fn merge_arities(
    into: &mut std::collections::HashMap<String, usize>,
    from: std::collections::HashMap<String, usize>,
) {
    for (k, v) in from {
        if k.starts_with("::") || k.starts_with('@') || k.starts_with('>') || k.starts_with('%') {
            into.insert(k, v);
        } else if let Some(name) = k.strip_prefix('?') {
            into.remove(name);
            into.insert(k, 0);
        } else {
            note_bare(into, &k, v);
        }
    }
}

/// The module path of a Harsh file, from its path under `src/`:
/// `first.hrs` and `first/mod.hrs` are `first`, `a/b.hrs` is `a::b`, and a
/// crate root -- `main.hrs`, `lib.hrs` -- is ``.
pub fn module_of(rel: &std::path::Path) -> String {
    module_of_in(rel, false)
}

/// `module_of` in a project that has a library (`src/lib.hrs`) or not.
/// Each Cargo target is a crate of its own (0.13; ChatGPT's second review
/// of 0.12.1): beside a library, `main.hrs` is the root `#main`, and every
/// binary under `bin/` is `#name` -- `bin/tool.hrs`, `bin/tool/main.hrs`,
/// with `bin/tool/x.hrs` its module `#name::x` -- so a function of a
/// binary's never shares a key with the library's (they did, and the file
/// read last lent its arity). Without a library `main.hrs` stays `` and the
/// other files are its modules.
pub fn module_of_in(rel: &std::path::Path, has_lib: bool) -> String {
    let mut segs: Vec<String> = rel
        .with_extension("")
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if segs.first().map(String::as_str) == Some("bin") && segs.len() > 1 {
        segs.remove(0);
        if segs.len() > 1 && matches!(segs.last().map(String::as_str), Some("main") | Some("mod")) {
            segs.pop();
        }
        segs[0] = format!("#{}", segs[0]);
        return segs.join("::");
    }
    if segs.len() == 1 && segs[0] == "main" && has_lib {
        return "#main".to_string();
    }
    if matches!(segs.last().map(String::as_str), Some("main") | Some("lib") | Some("mod")) {
        segs.pop();
    }
    segs.join("::")
}

/// The module or type a line's header opens a scope for: `mod NAME`,
/// `trait NAME`, `impl … NAME`, `impl … for NAME`. `at` is the line's first
/// token.
fn scope_opened(toks: &[Token], at: usize) -> Option<String> {
    let mut k = at;
    // `pub`, `pub(crate)`, `unsafe`.
    loop {
        if toks.get(k).map_or(false, |t| t.is_kw("pub")) {
            k += 1;
            if toks.get(k).map_or(false, |t| t.kind == Tk::Open('(')) {
                k = atom_end(toks, k, toks.len())?;
            }
        } else if toks.get(k).map_or(false, |t| t.is_kw("unsafe")) {
            k += 1;
        } else {
            break;
        }
    }
    let head = toks.get(k)?;
    if head.is_kw("mod") || head.is_kw("trait") {
        let n = toks.get(k + 1)?;
        return (n.kind == Tk::Ident).then(|| n.text.clone());
    }
    if !head.is_kw("impl") {
        return None;
    }
    // The type is the last name before a generic list, after `for` if
    // there is one; the header ends with its line.
    let mut name = None;
    let mut d = 0i32;
    let mut j = k + 1;
    while j < toks.len() && (j == k + 1 || toks[j].line_start.is_none()) {
        let t = &toks[j];
        match t.kind {
            Tk::Lt => d += 1,
            Tk::Gt => d -= 1,
            Tk::Colon if d == 0 => break,
            _ if t.text == ">>" => d -= 2,
            _ if t.text == "<<" => d += 2,
            _ if d == 0 && t.is_kw("for") => name = None,
            _ if d == 0 && t.is_kw("where") => break,
            Tk::Ident if d == 0 => name = Some(t.text.clone()),
            _ => {}
        }
        j += 1;
    }
    name
}

/// Paths named by out-of-line module declarations in this source file.
pub(crate) fn file_modules(toks: &[Token]) -> Vec<Vec<String>> {
    let starts: Vec<usize> = (0..toks.len()).filter(|&i| toks[i].line_start.is_some() && !toks[i].is_comment()).collect();
    let mut modules = Vec::new();
    let mut scope: Vec<(usize, String)> = Vec::new();
    for (n, &i) in starts.iter().enumerate() {
        let indent = toks[i].line_start.unwrap();
        while scope.last().is_some_and(|(d, _)| *d >= indent) { scope.pop(); }
        let next = starts.get(n + 1).copied().unwrap_or(toks.len());
        let line = &toks[i..next];
        let head = after_modifiers(line, 0);
        if !line.get(head).is_some_and(|t| t.is_kw("mod")) { continue; }
        let Some(name) = line.get(head + 1).filter(|t| t.kind == Tk::Ident) else { continue };
        if toks.get(next).and_then(|t| t.line_start).is_some_and(|d| d > indent) {
            scope.push((indent, name.text.clone()));
        } else {
            let mut path: Vec<String> = scope.iter().map(|(_, s)| s.clone()).collect();
            path.push(name.text.clone());
            modules.push(path);
        }
    }
    modules
}

/// `collect_arities` for a file that is module `prefix` (`a::b`, or `` for
/// a crate root).
pub fn collect_arities_in(toks: &[Token], prefix: &str) -> std::collections::HashMap<String, usize> {
    collect_constructors(toks);
    let mut m = std::collections::HashMap::new();
    // The scopes open at this point: (indentation of the header, name, what
    // it is). A function's body is open too, with no name: what it declares
    // is not a module's item, never imported nor seen by a glob.
    let mut scopes: Vec<(usize, String, Opened)> = Vec::new();
    let prefix_segs: Vec<&str> = prefix.split("::").filter(|s| !s.is_empty()).collect();
    let mut i = 0usize;
    while i < toks.len() {
        if let (Some(ind), false) = (toks[i].line_start, toks[i].is_comment()) {
            while scopes.last().map_or(false, |(d, _, _)| *d >= ind) {
                scopes.pop();
            }
            let at_module_level = scopes.iter().all(|(_, _, o)| *o == Opened::Mod);
            if let Some(s) = scope_opened(toks, i) {
                let head = after_modifiers(toks, i);
                let kind = if toks.get(head).map_or(false, |t| t.is_kw("mod")) { Opened::Mod } else { Opened::Type };
                if kind == Opened::Mod && at_module_level {
                    let mut module = prefix_segs.clone();
                    module.extend(scopes.iter().map(|(_, name, _)| name.as_str()));
                    let vis = visibility(toks, i, head, &module);
                    module.push(&s);
                    m.insert(format!("@::{}", module.join("::")), vis);
                }
                scopes.push((ind, s, kind));
            } else if toks.get(after_modifiers(toks, i)).map_or(false, |t| t.is_kw("fn")) {
                scopes.push((ind, String::new(), Opened::Fn));
            } else if at_module_level && toks.get(after_modifiers(toks, i)).map_or(false, |t| t.is_kw("use")) {
                // A module's `use` is one of its items (0.13): another module
                // reaches the function through it -- a re-export, `pub use
                // inner.scale` -- and a child's `use super.*` brings it in
                // with the parent's own items. Recorded with how far it is
                // visible, under the module it stands in.
                let mut module: Vec<&str> = prefix_segs.clone();
                module.extend(scopes.iter().map(|(_, s, _)| s.as_str()));
                let u = after_modifiers(toks, i);
                let end = ((u + 1)..toks.len()).find(|&k| toks[k].line_start.is_some()).unwrap_or(toks.len());
                let vis = visibility(toks, i, u, &module);
                let mut entries = Vec::new();
                use_entries(&toks[(u + 1)..end], &mut Vec::new(), &mut entries);
                let at = format!("::{}", module.join("::"));
                for (alias, path) in entries {
                    m.insert(format!(">{at}|{alias}"), 1);
                    m.insert(format!(">{at}|{alias}|{path}|{vis}"), 0);
                }
            }
        }
        if toks[i].is_kw("fn") && i + 1 < toks.len() && toks[i + 1].kind == Tk::Ident {
            let name = toks[i + 1].text.clone();
            let mut j = i + 2;
            // Skip generics.
            if j < toks.len() && toks[j].text == "<" {
                let mut d = 0i32;
                while j < toks.len() {
                    if toks[j].text == "<" { d += 1; }
                    if toks[j].text == ">" { d -= 1; if d == 0 { j += 1; break; } }
                    if toks[j].text == ">>" { d -= 2; if d <= 0 { j += 1; break; } }
                    j += 1;
                }
            }
            // Parameters run to `->`, the block-opening `:`/`do`, or `where`.
            let mut n = 0usize;
            let mut k = j;
            let mut bare_seen = false;
            let mut annotated = false;
            // The header ends with its line: a line at or left of the `fn`'s
            // is the body or the next item, never more parameters.
            let fn_ind = (0..=i).rev().find_map(|q| toks[q].line_start).unwrap_or(0);
            while k < toks.len() {
                let t = &toks[k];
                if t.text == "->" || t.is_kw("where") || t.is_kw("do") {
                    break;
                }
                if t.line_start.map_or(false, |li| li <= fn_ind) {
                    break;
                }
                if t.kind == Tk::Colon {
                    // A colon at depth 0 that is not inside a group: a bare
                    // parameter's type annotation, once, or the block opener.
                    // (It skipped every colon after a bare parameter, and with
                    // no `->` ran on into the next function: found writing the
                    // developer book, 0.7.3.)
                    if bare_seen && !annotated {
                        annotated = true;
                        k += 1;
                        continue;
                    }
                    break;
                }
                if t.kind == Tk::Open('(') {
                    if let Some(e) = atom_end(toks, k, toks.len()) {
                        // Each group: one parameter, or several by commas;
                        // `self` counts; an empty group counts nothing.
                        let inner = &toks[(k + 1)..(e - 1)];
                        let sig: Vec<&Token> = inner.iter().filter(|t| !t.is_comment()).collect();
                        if !sig.is_empty() {
                            let mut d = 0i32;
                            let mut parts = 1usize;
                            for t in &sig {
                                match t.kind {
                                    Tk::Open(_) => d += 1,
                                    Tk::Close(_) => d -= 1,
                                    Tk::Comma if d == 0 => parts += 1,
                                    _ => {}
                                }
                            }
                            // A trailing comma adds no parameter.
                            if sig.last().map(|t| t.kind == Tk::Comma).unwrap_or(false) {
                                parts -= 1;
                            }
                            n += parts;
                        }
                        k = e;
                        continue;
                    }
                }
                if t.kind == Tk::Ident && !bare_seen && n == 0 {
                    // A bare parameter: `fn f name: T`.
                    bare_seen = true;
                    n = 1;
                }
                k += 1;
            }
            let mut path: Vec<&str> = prefix_segs.clone();
            path.extend(scopes.iter().filter(|(_, _, o)| *o != Opened::Fn).map(|(_, s, _)| s.as_str()));
            path.push(&name);
            m.insert(format!("::{}", path.join("::")), n);
            // A module's own function: how far it is visible, for globs (0.13:
            // a glob brings in only what it can see, so a private `scale`
            // behind a second glob is no ambiguity). Its header is the line
            // the `fn` stands on; `scopes` holds that line's own marker.
            let enclosing = &scopes[..scopes.len().saturating_sub(1)];
            if enclosing.iter().all(|(_, _, o)| *o == Opened::Mod) {
                let line = (0..=i).rev().find(|&q| toks[q].line_start.is_some()).unwrap_or(0);
                let module = &path[..(path.len() - 1)];
                m.insert(format!("@::{}", path.join("::")), visibility(toks, line, i, module));
            }
            note_bare(&mut m, &name, n);
            i = k;
            continue;
        }
        i += 1;
    }
    m
}

/// What a scope `collect_arities_in` tracks is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Mod,
    /// An `impl`'s or a trait's body: its functions are its type's.
    Type,
    /// A function's body.
    Fn,
}

/// The index of an item's keyword after its modifiers -- `pub`,
/// `pub(crate)`, `unsafe`, `const`, `async`, `default`, `extern "C"` --
/// from `at`, the line's first token.
fn after_modifiers(toks: &[Token], at: usize) -> usize {
    let mut k = at;
    loop {
        let Some(t) = toks.get(k) else { return k };
        if t.is_kw("pub") {
            k += 1;
            if toks.get(k).map_or(false, |t| t.kind == Tk::Open('(')) {
                k = atom_end(toks, k, toks.len()).unwrap_or(k + 1);
            }
        } else if t.is_kw("unsafe") || t.is_kw("const") || t.is_kw("async") || t.is_kw("default") {
            k += 1;
        } else if t.is_kw("extern") {
            k += 1;
            if toks.get(k).map_or(false, |t| t.kind == Tk::Str) {
                k += 1;
            }
        } else {
            return k;
        }
    }
}

const PUBLIC_VISIBILITY: usize = usize::MAX;

fn visible_from(owner: &[String], within: usize, viewer: &[String]) -> bool {
    let owner_crate = owner.first().filter(|m| m.starts_with('#'));
    let viewer_crate = viewer.first().filter(|m| m.starts_with('#'));
    within == PUBLIC_VISIBILITY || (owner_crate == viewer_crate && viewer.starts_with(&owner[..within.min(owner.len())]))
}

/// Public items are visible across crates. Restricted visibility is the
/// prefix length within the declaring crate, including zero for its root.
fn visibility(toks: &[Token], line: usize, kw: usize, module: &[&str]) -> usize {
    let root = usize::from(module.first().map_or(false, |m| m.starts_with('#')));
    let Some(p) = (line..kw).find(|&k| toks[k].is_kw("pub")) else { return module.len() };
    if toks.get(p + 1).map_or(true, |t| t.kind != Tk::Open('(')) {
        return PUBLIC_VISIBILITY;
    }
    let inner: Vec<&str> = toks[(p + 2)..kw]
        .iter()
        .take_while(|t| t.kind != Tk::Close(')'))
        .filter(|t| t.kind == Tk::Ident)
        .map(|t| t.text.as_str())
        .collect();
    match inner.as_slice() {
        ["crate"] => root,
        ["super"] => module.len().saturating_sub(1).max(root),
        ["self"] => module.len(),
        // `pub (in path)`: the path from the item's own module, as Rust reads
        // it -- `crate`, `self` or `super` first, then `super`s or names --
        // and it must name the module or one of its ancestors (1.0.0-rc.1,
        // the user's ruling; until then any path but `in crate.…` was read
        // as private). Anything else stays private, the safe side.
        ["in", first, rest @ ..] => {
            let mut path: Vec<&str> = match *first {
                "crate" => module[..root].to_vec(),
                "self" => module.to_vec(),
                "super" => module[..module.len().saturating_sub(1).max(root)].to_vec(),
                _ => return module.len(),
            };
            for seg in rest {
                match *seg {
                    "super" if path.len() > root => {
                        path.pop();
                    }
                    "super" | "crate" | "in" => return module.len(),
                    "self" => {}
                    name => path.push(name),
                }
            }
            if module.starts_with(&path) {
                path.len()
            } else {
                module.len()
            }
        }
        _ => module.len(),
    }
}

/// Does the last `>` (or `>>`) before `at` close a generic list opened by
/// `.<` -- Harsh's turbofish? Walks back to its `<` and looks for the dot.
/// Is the token at `k` in a type, after a `:` or `->` -- `let v: Vec<&'a T>`,
/// `(a: HashMap<K, V>)` -- with no `=`, `=>`, `;`, opener or closure bar
/// between? Its angles are a generic list's.
fn in_type_position(toks: &[Token], from: usize, k: usize) -> bool {
    let mut d = 0i32;
    let mut j = k;
    while j > from {
        j -= 1;
        match toks[j].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                if d == 0 {
                    return false;
                }
                d -= 1;
            }
            Tk::Colon if d == 0 => return true,
            Tk::Punct if d == 0 && toks[j].text == "->" => return true,
            Tk::Punct if d == 0 && toks[j].text == "|" => return false,
            Tk::Eq | Tk::FatArrow | Tk::Semi if d == 0 => return false,
            _ => {}
        }
    }
    false
}

/// Is the token at `k` inside a turbofish's list, `.<Vec<u8>>`, or a
/// qualified path's, `<Dog as Animal>`? Its angles are a generic list's,
/// never a comparison. (An `impl` header's are too; the caller checks.)
fn in_turbofish(toks: &[Token], from: usize, k: usize) -> bool {
    let mut d = 0i32;
    let mut p = 0i32;
    let mut j = k;
    while j > from {
        j -= 1;
        match toks[j].kind {
            Tk::Gt => d += 1,
            Tk::Punct if toks[j].text == ">>" => d += 2,
            Tk::Lt => {
                if d == 0 {
                    // A turbofish, `.<T>`, or a qualified path,
                    // `<Dog as Animal>.name$`, which follows no operand.
                    return j == from || toks[j - 1].kind == Tk::Dot || !ends_operand(&toks[j - 1]);
                }
                d -= 1;
            }
            Tk::Close(')') => p += 1,
            Tk::Open('(') => {
                if p == 0 {
                    return false;
                }
                p -= 1;
            }
            Tk::Semi | Tk::Eq | Tk::Open(_) | Tk::Close(_) => return false,
            _ => {}
        }
    }
    false
}

fn closes_turbofish(toks: &[Token], from: usize, at: usize) -> bool {
    let Some(k) = (from..at).rev().find(|&k| !toks[k].is_comment()) else { return false };
    let mut d = 0i32;
    let mut j = k + 1;
    while j > from {
        j -= 1;
        match toks[j].kind {
            Tk::Gt => d += 1,
            Tk::Punct if toks[j].text == ">>" => d += 2,
            Tk::Lt => {
                d -= 1;
                if d == 0 {
                    return j > from && toks[j - 1].kind == Tk::Dot;
                }
            }
            Tk::Semi | Tk::Open('{') | Tk::Close('}') => return false,
            _ => {}
        }
    }
    false
}

/// Is `name` a constructor -- declared by the files read so far, or the
/// prelude's? (The formatter's layout of `&` asks too.)
pub fn is_constructor_name(name: &str) -> bool {
    matches!(name, "Some" | "Ok" | "Err") || is_declared_constructor(name)
}

/// The head `toks[i..head_end]` is a constructor: its last name (`Some`,
/// `Point`, `Route.Home`'s `Home`) is one the files declare, or the
/// prelude's. Any other name -- a function, a constant, a constructor from
/// another crate -- keeps the isolation rule: `f (&x)`.
fn is_constructor_head(toks: &[Token], i: usize, head_end: usize) -> bool {
    let Some(last) = (i..head_end).rev().find(|&k| toks[k].kind == Tk::Ident) else { return false };
    let name = toks[last].text.as_str();
    matches!(name, "Some" | "Ok" | "Err") || is_declared_constructor(name)
}

/// `&x`, `& x`, `&mut x`, `& mut x`, `mut x`, `ref x`, `ref mut x` starting at
/// `k`, as the only argument: the prefix, one atom, then nothing that could be
/// a further argument. Returns the argument's end.
fn prefixed_single_arg(toks: &[Token], k: usize, to: usize) -> Option<usize> {
    let mut j = k;
    let amp = toks[j].kind == Tk::Punct && toks[j].text == "&";
    if amp {
        j += 1;
        if j < to && toks[j].is_kw("mut") {
            j += 1;
        }
    } else if toks[j].is_kw("mut") {
        j += 1;
    } else if toks[j].is_kw("ref") {
        j += 1;
        if j < to && toks[j].is_kw("mut") {
            j += 1;
        }
    } else {
        return None;
    }
    if j >= to {
        return None;
    }
    let e = atom_end(toks, j, to)?;
    if e < to && atom_end(toks, e, to).is_some() {
        return None; // more arguments: each is isolated, `Rgb (mut r) g b`
    }
    Some(e)
}

/// After a callee ending at `e`, do the tokens up to `c` form its arguments
/// alone -- atoms, one after another -- so that `toks[..c]` is one call?
fn is_application(toks: &[Token], e: usize, c: usize) -> bool {
    let mut k = e;
    while k < c {
        match atom_end(toks, k, c) {
            Some(n) if n > k => k = n,
            _ => return false,
        }
    }
    true
}

