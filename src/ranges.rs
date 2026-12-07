// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A range's bounds, isolated before conversion (the user's rule of
//! 2026-11-29, with CarLab's C3; since 0.12.0 a range is never an atom): by
//! Rust's precedence a range binds last, so a range argument is isolated,
//! `f (x..)`, and a bound that is not an atom is isolated too, at either
//! end, with `..` or `..=`:
//!
//! ```text
//! &v[a.len().min(1)..]   ->  &v[(a <- len$ <- min 1)..]
//! &v[g(n)..]             ->  &v[(g n)..]
//! &v[n..g(n)]            ->  &v[n..(g n)]
//! (0..=g(n))             ->  (0..=(g n))
//! &v[a.len()..]          ->  &v[(a <- len$)..]
//! ```
//!
//! Done on the Rust, before the converter reads it: a pair of parentheses
//! around an operand never changes what Rust means, so the meaning is safe
//! by construction, and the converter writes them as Harsh's isolation
//! parens. An operator bound (`n + 1..`) stays bare: operators bind looser
//! than a range in both languages. Left alone: a single name, path or
//! literal (an atom), a bound already in a group, `..base` in a struct
//! literal (not a range), and everything inside a macro's brace body or an
//! attribute (not Harsh's to touch).

use crate::lex::{Tk, Token};

/// Rust keywords that end an operand: what stands before or after them is
/// not part of a bound. `self`, `Self`, `super`, `crate` are names.
const STOPS: &[&str] = &[
    "as", "in", "if", "else", "match", "return", "break", "continue", "let", "for", "while", "loop", "move", "mut",
    "ref", "where", "fn", "impl", "unsafe", "async", "const", "static", "dyn", "type", "use", "pub", "mod", "struct",
    "enum", "trait", "true", "false",
];

fn is_name(t: &Token) -> bool {
    t.kind == Tk::Ident && !STOPS.contains(&t.text.as_str())
}

fn is_literal(t: &Token) -> bool {
    matches!(t.kind, Tk::Int | Tk::Float | Tk::Str | Tk::Char) || t.is_kw("true") || t.is_kw("false")
}

fn is_punct(t: &Token, p: &str) -> bool {
    t.kind == Tk::Punct && t.text == p
}

/// `src` with every range bound that is not an atom wrapped in parentheses.
/// On a lex error the source is returned as it is: the converter reports it.
pub fn isolate_range_bounds(src: &str) -> String {
    let Ok(all) = crate::lex::lex_rust(src) else { return src.to_string() };
    let sig: Vec<&Token> = all.iter().filter(|t| !t.is_comment()).collect();
    let n = sig.len();
    // Matching groups, both ways.
    let mut close_of = vec![usize::MAX; n];
    let mut open_of = vec![usize::MAX; n];
    let mut stack: Vec<usize> = Vec::new();
    for (i, t) in sig.iter().enumerate() {
        match t.kind {
            Tk::Open(_) => stack.push(i),
            Tk::Close(_) => {
                if let Some(o) = stack.pop() {
                    close_of[o] = i;
                    open_of[i] = o;
                }
            }
            _ => {}
        }
    }
    // Not Harsh's to touch: a macro's brace body (`m! { .. }`, its DSL) and an
    // attribute (`#[..]`, `#![..]`).
    let mut skip = vec![false; n];
    for i in 0..n {
        let body = matches!(sig[i].kind, Tk::Open('{')) && i > 0 && is_punct(sig[i - 1], "!");
        let attr = matches!(sig[i].kind, Tk::Open('['))
            && i > 0
            && (sig[i - 1].kind == Tk::Hash || (is_punct(sig[i - 1], "!") && i > 1 && sig[i - 2].kind == Tk::Hash));
        if (body || attr) && close_of[i] != usize::MAX {
            for s in skip.iter_mut().take(close_of[i] + 1).skip(i) {
                *s = true;
            }
        }
    }
    // A generic list `<..>` before index `k` (its `>`): the index of its `<`.
    let generic_open = |k: usize| -> Option<usize> {
        let mut d = 0i32;
        let mut j = k;
        loop {
            match sig[j].kind {
                Tk::Gt => d += 1,
                Tk::Lt => {
                    d -= 1;
                    if d == 0 {
                        return Some(j);
                    }
                }
                Tk::Open(_) | Tk::Close(_) | Tk::Semi => return None,
                _ => {}
            }
            if j == 0 {
                return None;
            }
            j -= 1;
        }
    };
    // The first index of the postfix chain ending at `end` (inclusive), or
    // None when `end` does not end an operand.
    let left_start = |end: usize| -> Option<usize> {
        let mut j = end;
        // What `j` is now: the last token of the part read so far.
        loop {
            let t = sig[j];
            let start_of_part = if is_punct(t, "?") {
                if j == 0 {
                    return None;
                }
                j -= 1;
                continue;
            } else if matches!(t.kind, Tk::Close(_)) {
                let o = open_of[j];
                if o == usize::MAX {
                    return None;
                }
                o
            } else if is_name(t) || is_literal(t) || t.kind == Tk::TupleIdx {
                j
            } else {
                return None;
            };
            // What comes before this part continues the chain?
            if start_of_part == 0 {
                return Some(0);
            }
            let p = sig[start_of_part - 1];
            let part_is_group = matches!(t.kind, Tk::Close(_));
            if part_is_group && (is_name(p) || matches!(p.kind, Tk::Close(_)) || p.kind == Tk::TupleIdx) {
                // A call or an index: `f(..)`, `a[..]`, `f(x)(y)`.
                j = start_of_part - 1;
            } else if part_is_group && is_punct(p, "!") && start_of_part >= 2 && is_name(sig[start_of_part - 2]) {
                // A macro call, `m!(..)`: the name is the part's start.
                let s = start_of_part - 2;
                if s > 0 && matches!(sig[s - 1].kind, Tk::Dot | Tk::LArrow | Tk::PathSep) && s >= 2 {
                    j = s - 2;
                } else {
                    return Some(s);
                }
            } else if part_is_group && p.kind == Tk::Gt {
                // A turbofish before the call: `f::<T>(..)`.
                let lt = generic_open(start_of_part - 1)?;
                if lt == 0 || sig[lt - 1].kind != Tk::PathSep || lt < 2 {
                    return Some(start_of_part);
                }
                j = lt - 2;
            } else if t.kind == Tk::TupleIdx {
                // `.0` belongs to what is before it.
                if start_of_part == 0 {
                    return None;
                }
                j = start_of_part - 1;
            } else if matches!(p.kind, Tk::Dot | Tk::LArrow | Tk::PathSep) && start_of_part >= 2 {
                j = start_of_part - 2;
            } else {
                return Some(start_of_part);
            }
        }
    };
    // The last index of the postfix chain starting at `start`, or None.
    let right_end = |start: usize| -> Option<usize> {
        let t = sig[start];
        let mut j = if matches!(t.kind, Tk::Open('(') | Tk::Open('[')) {
            let c = close_of[start];
            if c == usize::MAX {
                return None;
            }
            c
        } else if is_name(t) || is_literal(t) {
            start
        } else {
            return None;
        };
        loop {
            let Some(nx) = sig.get(j + 1) else { return Some(j) };
            match nx.kind {
                Tk::Open('(') | Tk::Open('[') => {
                    let c = close_of[j + 1];
                    if c == usize::MAX {
                        return Some(j);
                    }
                    j = c;
                }
                Tk::TupleIdx => j += 1,
                Tk::Dot | Tk::LArrow | Tk::PathSep => match sig.get(j + 2) {
                    Some(a) if is_name(a) || a.kind == Tk::Int => j += 2,
                    Some(a) if a.kind == Tk::Lt && nx.kind == Tk::PathSep => {
                        // `::<T>`: to its `>`.
                        let mut d = 0i32;
                        let mut k = j + 2;
                        loop {
                            match sig.get(k).map(|t| t.kind.clone()) {
                                Some(Tk::Lt) => d += 1,
                                Some(Tk::Gt) => {
                                    d -= 1;
                                    if d == 0 {
                                        break;
                                    }
                                }
                                None => return Some(j),
                                _ => {}
                            }
                            k += 1;
                        }
                        j = k;
                    }
                    _ => return Some(j),
                },
                Tk::Punct if nx.text == "?" => j += 1,
                Tk::Punct if nx.text == "!" && matches!(sig.get(j + 2).map(|t| t.kind.clone()), Some(Tk::Open('(')) | Some(Tk::Open('['))) => {
                    let c = close_of[j + 2];
                    if c == usize::MAX {
                        return Some(j);
                    }
                    j = c;
                }
                _ => return Some(j),
            }
        }
    };
    // An atom needs no parens: one token, a path of names (`A::B`), or one
    // group (`(..)`, `[..]`).
    let is_atom = |a: usize, b: usize| -> bool {
        if a == b || (matches!(sig[a].kind, Tk::Open(_)) && close_of[a] == b) {
            return true;
        }
        // A path of names (`A::B`), then any tight indexes: in Harsh a tight
        // `[..]` is part of its atom (`arr[1]`, the user's rule, 2026-09-11).
        let mut k = a;
        if !is_name(sig[k]) {
            return false;
        }
        while k + 2 <= b && sig[k + 1].kind == Tk::PathSep && is_name(sig[k + 2]) {
            k += 2;
        }
        while k < b && sig[k + 1].kind == Tk::Open('[') && sig[k + 1].span.lo == sig[k].span.hi && close_of[k + 1] != usize::MAX {
            k = close_of[k + 1];
        }
        k == b
    };
    let mut inserts: Vec<(u32, &str)> = Vec::new();
    for k in 0..n {
        if sig[k].kind != Tk::DotDot || skip[k] {
            continue;
        }
        // `..base` in a struct literal is not a range, nor is a rest
        // pattern: after `,` or `{` inside braces.
        let rest_or_base = k > 0 && matches!(sig[k - 1].kind, Tk::Comma | Tk::Open('{'));
        if k > 0 && !rest_or_base {
            if let Some(a) = left_start(k - 1) {
                if !is_atom(a, k - 1) {
                    inserts.push((sig[a].span.lo, "("));
                    inserts.push((sig[k - 1].span.hi, ")"));
                }
            }
        }
        if rest_or_base {
            continue;
        }
        if k + 1 < n {
            if let Some(b) = right_end(k + 1) {
                if !is_atom(k + 1, b) {
                    inserts.push((sig[k + 1].span.lo, "("));
                    inserts.push((sig[b].span.hi, ")"));
                }
            }
        }
    }
    if inserts.is_empty() {
        return src.to_string();
    }
    // Opening parens go before what sits at the same offset, closing ones
    // after: sort by offset, `)` first at a shared offset.
    inserts.sort_by(|x, y| x.0.cmp(&y.0).then((x.1 == "(").cmp(&(y.1 == "("))));
    let mut out = String::with_capacity(src.len() + inserts.len());
    let mut at = 0usize;
    for (off, s) in inserts {
        let off = off as usize;
        out.push_str(&src[at..off]);
        out.push_str(s);
        at = off;
    }
    out.push_str(&src[at..]);
    out
}

/// Rust's binding power of the binary operator at `k`, `None` when the
/// token is not one there (a prefix, or not an operator).
fn rust_binop(sig: &[&Token], k: usize) -> Option<u8> {
    let t = sig[k];
    let after_operand = k > 0 && rust_ends_operand(sig[k - 1]);
    let p = match t.kind {
        Tk::DotDot => 4,
        Tk::Lt | Tk::Gt => 7,
        Tk::Ident if t.text == "as" => 14,
        Tk::Punct => match t.text.as_str() {
            "||" => 5,
            "&&" => 6,
            "==" | "!=" | "<=" | ">=" => 7,
            "|" => 8,
            "^" => 9,
            "&" => 10,
            "<<" | ">>" => 11,
            "+" | "-" => 12,
            "*" | "/" | "%" => 13,
            _ => return None,
        },
        _ => return None,
    };
    // A range may have no start: `..n`.
    if !after_operand && t.kind != Tk::DotDot {
        return None;
    }
    Some(p)
}

/// Does the `>` at `k` close a generic list, `Vec<u8>`? It does when an
/// unmatched `<` comes before it in the same group and statement.
fn closes_generic(sig: &[&Token], k: usize) -> bool {
    let mut d = 0i32;
    let mut p = 0i32;
    let mut j = k;
    while j > 0 {
        j -= 1;
        match sig[j].kind {
            Tk::Gt => d += 1,
            Tk::Lt => {
                if d == 0 {
                    return true;
                }
                d -= 1;
            }
            Tk::Punct if sig[j].text == ">>" => d += 2,
            Tk::Punct if matches!(sig[j].text.as_str(), "&&" | "||" | "==" | "!=") => return false,
            // A tuple inside the list, `Vec<(i32, i32)>`.
            Tk::Close(')') => p += 1,
            Tk::Open('(') if p > 0 => p -= 1,
            // `Iterator<Item = &'a str>`: an `=` may sit inside the list.
            Tk::Semi | Tk::Open(_) | Tk::Close(_) => return false,
            _ => {}
        }
    }
    false
}

fn rust_ends_operand(t: &Token) -> bool {
    match t.kind {
        Tk::Ident => !crate::rules::is_keyword(&t.text) || matches!(t.text.as_str(), "self" | "Self" | "crate" | "super"),
        Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::TupleIdx | Tk::Close(_) => true,
        Tk::Punct => t.text == "?",
        _ => false,
    }
}

/// One operand of the operator at `k` in Rust, by precedence: does it hold a
/// space, or a part Harsh writes with one -- a field or method (`<-`), a
/// call with arguments (juxtaposition)? Returns `(gappy, lo, hi)`, token
/// indexes of the operand.
fn rust_operand(sig: &[&Token], close_of: &[usize], open_of: &[usize], k: usize, p: u8, left: bool, chains: bool) -> (bool, usize, usize) {
    let n = sig.len();
    let mut gappy = false;
    let call_group = |o: usize| -> bool {
        // A group right after a name, a `)`, `]`, `>` or a macro's `!`, with
        // something in it: a call with arguments.
        chains && o > 0 && close_of[o] != usize::MAX && close_of[o] > o + 1
            && (is_name(sig[o - 1]) || matches!(sig[o - 1].kind, Tk::Close(_) | Tk::Gt) || is_punct(sig[o - 1], "!"))
    };
    if left {
        let mut j = k; // first index included so far
        while j > 0 {
            let t = sig[j - 1];
            let start = match t.kind {
                Tk::Close('}') => break,
                Tk::Close(_) => {
                    let o = open_of[j - 1];
                    if o == usize::MAX {
                        break;
                    }
                    if matches!(t.kind, Tk::Close(')')) && call_group(o) {
                        gappy = true;
                    }
                    o
                }
                Tk::Open(_) => break,
                Tk::Ident if !rust_ends_operand(t) && t.text != "as" => break,
                Tk::Dot | Tk::LArrow => {
                    if chains && sig.get(j).map_or(false, |x| x.kind == Tk::Ident) {
                        gappy = true;
                    }
                    j - 1
                }
                Tk::PathSep | Tk::TupleIdx | Tk::Ident | Tk::Int | Tk::Float | Tk::Str | Tk::Char => {
                    if t.text == "as" {
                        gappy = true;
                    }
                    j - 1
                }
                _ => {
                    if let Some(q) = rust_binop(sig, j - 1) {
                        if q < p {
                            break;
                        }
                        gappy = true;
                        j - 1
                    } else if t.kind == Tk::Punct && matches!(t.text.as_str(), "-" | "!" | "&" | "*" | "?") {
                        j - 1
                    } else {
                        break;
                    }
                }
            };
            if chains && j < k && sig[j].span.lo > sig[j - 1].span.hi {
                gappy = true;
            }
            j = start;
        }
        (gappy, j, k)
    } else {
        let mut j = k + 1;
        while j < n {
            let t = sig[j];
            let next = match t.kind {
                Tk::Open('{') => break,
                Tk::Open(_) => {
                    let c = close_of[j];
                    if c == usize::MAX {
                        break;
                    }
                    if matches!(t.kind, Tk::Open('(')) && call_group(j) {
                        gappy = true;
                    }
                    c + 1
                }
                Tk::Close(_) => break,
                Tk::Ident if !rust_ends_operand(t) && t.text != "as" => break,
                Tk::Dot | Tk::LArrow => {
                    if chains && sig.get(j + 1).map_or(false, |x| x.kind == Tk::Ident) {
                        gappy = true;
                    }
                    j + 1
                }
                Tk::PathSep | Tk::TupleIdx | Tk::Ident | Tk::Int | Tk::Float | Tk::Str | Tk::Char => {
                    if t.text == "as" {
                        gappy = true;
                    }
                    j + 1
                }
                _ => {
                    if let Some(q) = rust_binop(sig, j) {
                        if q <= p {
                            break;
                        }
                        gappy = true;
                        j + 1
                    } else if t.kind == Tk::Punct && matches!(t.text.as_str(), "-" | "!" | "&" | "*" | "?") {
                        j + 1
                    } else {
                        break;
                    }
                }
            };
            if chains && j > k + 1 && sig[j].span.lo > sig[j - 1].span.hi {
                gappy = true;
            }
            j = next;
        }
        (gappy, k + 1, j)
    }
}

/// Rust whose spacing would contradict precedence once written in Harsh
/// (the user's ruling, 2026-12-02) is respaced or isolated first, on the
/// Rust, which changes no meaning: a tight operator next to an operand that
/// Harsh writes with a space -- `v.len()-1`, `f(x)+1` -- is spaced, `v <-
/// len$ - 1`; a tight range whose bound holds one -- `0..n - 1`,
/// `a + 1..b` -- has that bound isolated, `0..(n - 1)`. Repeated until
/// nothing changes: spacing one operator can widen another's operand.
pub fn harsh_spacing(src: &str) -> String {
    respace(src, true)
}

/// A tight range whose bound holds a binary operator, with that bound
/// isolated: the Rust `hrs` writes keeps those parentheses (2026-12-02).
pub fn isolate_operator_bounds(src: &str) -> String {
    respace(src, false)
}

fn respace(src: &str, chains: bool) -> String {
    let mut cur = src.to_string();
    for _ in 0..8 {
        let Ok(all) = crate::lex::lex_rust(&cur) else { return cur };
        let sig: Vec<&Token> = all.iter().filter(|t| !t.is_comment()).collect();
        let n = sig.len();
        let mut close_of = vec![usize::MAX; n];
        let mut open_of = vec![usize::MAX; n];
        let mut stack: Vec<usize> = Vec::new();
        for (i, t) in sig.iter().enumerate() {
            match t.kind {
                Tk::Open(_) => stack.push(i),
                Tk::Close(_) => {
                    if let Some(o) = stack.pop() {
                        close_of[o] = i;
                        open_of[i] = o;
                    }
                }
                _ => {}
            }
        }
        // Not Harsh's: a macro's brace body, an attribute.
        let mut skip = vec![false; n];
        for i in 0..n {
            // A macro's brace body is its DSL's; its `( )` and `[ ]`
            // arguments are converted like any call's.
            let mac = matches!(sig[i].kind, Tk::Open('{')) && i > 1 && is_punct(sig[i - 1], "!") && is_name(sig[i - 2]) && sig[i - 2].span.hi == sig[i - 1].span.lo;
            let attr = matches!(sig[i].kind, Tk::Open('[')) && i > 0 && (sig[i - 1].kind == Tk::Hash || (is_punct(sig[i - 1], "!") && i > 1 && sig[i - 2].kind == Tk::Hash));
            if (mac || attr) && close_of[i] != usize::MAX {
                for s in skip.iter_mut().take(close_of[i] + 1).skip(i) {
                    *s = true;
                }
            }
        }
        // A unary minus stands against what it negates in Harsh (the user,
        // 2026-12-06): Rust's `x + - y` is written `x + -y`. A minus where
        // no operand ends before it is unary; only whitespace is removed.
        if chains {
            let gaps: Vec<(usize, usize)> = (0..n)
                .filter(|&k| !skip[k] && is_punct(sig[k], "-") && (k == 0 || !rust_ends_operand(sig[k - 1])))
                .filter(|&k| k + 1 < n && sig[k + 1].span.lo > sig[k].span.hi && !matches!(sig[k + 1].kind, Tk::Close(_) | Tk::Comma | Tk::Semi))
                .map(|k| (sig[k].span.hi as usize, sig[k + 1].span.lo as usize))
                .filter(|&(lo, hi)| cur[lo..hi].chars().all(char::is_whitespace))
                .collect();
            if !gaps.is_empty() {
                let mut out = String::with_capacity(cur.len());
                let mut at = 0usize;
                for (lo, hi) in gaps {
                    out.push_str(&cur[at..lo]);
                    at = hi;
                }
                out.push_str(&cur[at..]);
                cur = out;
                continue;
            }
        }
        let mut inserts: Vec<(u32, &str)> = Vec::new();
        let mut spaces: Vec<(u32, u32)> = Vec::new();
        let mut edits_one_side: Vec<(u32, &str)> = Vec::new();
        for k in 1..n {
            if skip[k] {
                continue;
            }
            let t = sig[k];
            let Some(p) = rust_binop(sig.as_slice(), k) else { continue };
            let tl = sig[k - 1].span.hi == t.span.lo;
            let tr = k + 1 < n && sig[k + 1].span.lo == t.span.hi && !matches!(sig[k + 1].kind, Tk::Close(_) | Tk::Comma | Tk::Semi);
            // An operator spaced on one side only is refused in Harsh (the
            // user, 2026-12-03): `y> x`, which a macro's tokens can give,
            // is written `y > x`. A closure's bar, `as` and the shifts are
            // not judged; a `>` closing a generic list, `Vec<u8> =`, is not
            // a comparison.
            let has_r = k + 1 < n && !matches!(sig[k + 1].kind, Tk::Close(_) | Tk::Comma | Tk::Semi);
            if chains
                && t.kind != Tk::DotDot
                && has_r
                && tl != tr
                && !matches!(t.text.as_str(), "|" | "as" | "<<" | ">>")
                && !(t.kind == Tk::Gt && closes_generic(sig.as_slice(), k))
            {
                if tl {
                    edits_one_side.push((t.span.lo, " "));
                } else {
                    edits_one_side.push((t.span.hi, " "));
                }
                continue;
            }
            // `<` / `>` of a generic list are left alone: only `..` and the
            // operators that cannot be generics are judged.
            if matches!(t.kind, Tk::Lt | Tk::Gt) {
                continue;
            }
            let range = t.kind == Tk::DotDot;
            if range {
                if tl {
                    let (g, lo, hi) = rust_operand(sig.as_slice(), &close_of, &open_of, k, p, true, chains);
                    if g && lo < hi {
                        inserts.push((sig[lo].span.lo, "("));
                        inserts.push((sig[hi - 1].span.hi, ")"));
                    }
                }
                if tr {
                    let (g, lo, hi) = rust_operand(sig.as_slice(), &close_of, &open_of, k, p, false, chains);
                    if g && lo < hi {
                        inserts.push((sig[lo].span.lo, "("));
                        inserts.push((sig[hi - 1].span.hi, ")"));
                    }
                }
                continue;
            }
            if !(tl && tr) || !chains {
                continue;
            }
            let (gl, _, _) = rust_operand(sig.as_slice(), &close_of, &open_of, k, p, true, chains);
            let (gr, _, _) = rust_operand(sig.as_slice(), &close_of, &open_of, k, p, false, chains);
            if gl || gr {
                spaces.push((t.span.lo, t.span.hi));
            }
        }
        if inserts.is_empty() && spaces.is_empty() && edits_one_side.is_empty() {
            return cur;
        }
        let mut edits: Vec<(u32, String)> = Vec::new();
        for (o, s) in edits_one_side {
            edits.push((o, s.to_string()));
        }
        for (o, s) in inserts {
            edits.push((o, s.to_string()));
        }
        for (lo, hi) in spaces {
            edits.push((lo, " ".to_string()));
            edits.push((hi, " ".to_string()));
        }
        // At a shared offset: `)` and spaces before `(`.
        edits.sort_by(|x, y| x.0.cmp(&y.0).then((x.1 == "(").cmp(&(y.1 == "("))));
        let mut out = String::with_capacity(cur.len() + edits.len());
        let mut at = 0usize;
        for (off, s) in edits {
            let off = off as usize;
            out.push_str(&cur[at..off]);
            out.push_str(&s);
            at = off;
        }
        out.push_str(&cur[at..]);
        cur = out;
    }
    cur
}

/// The Rust `hrs` writes, without the parentheses Rust does not need (the
/// user's ruling, 2026-11-29: rustc kept flagging them). One rule: a group
/// whose whole inside is a *postfix chain* -- a name, literal or path
/// followed only by calls, method calls, fields, indexing, `?` -- binds
/// tighter than any operator around it, so its parentheses go where rustc's
/// `unused_parens` would warn of them (a `let`'s or an assignment's value,
/// `return`, `break`, an `if`/`while`/`match`/`for` head, a call's argument,
/// a closure's body, a block's last value, an index) and around a range's
/// bound -- not elsewhere, so a programmer's own `a - (b.c())` stays and
/// Rust that builds without warnings round-trips exactly. Kept:
///
/// - a call's or a pattern's own list: after a name, `)`, `]`, `!` (a
///   macro), or `::<..>`;
/// - a group followed by `(`: `(self.f)(x)` calls a field, `self.f(x)` a
///   method -- different code;
/// - an operator, a comma, `..`, a unary prefix, `as`, a closure, a block
///   inside: possibly needed, left;
/// - `()`, the unit value;
/// - everything inside a macro call or an attribute: their tokens.
///
/// Every map entry after a removed byte moves back with it, so rustc's
/// errors still land on the Harsh line and column.
pub fn drop_unneeded_parens(out: &mut String, map: &mut [crate::emit::MapEntry]) {
    let Ok(all) = crate::lex::lex_rust(out) else { return };
    let sig: Vec<&Token> = all.iter().filter(|t| !t.is_comment()).collect();
    let n = sig.len();
    let mut close_of = vec![usize::MAX; n];
    let mut stack: Vec<usize> = Vec::new();
    for (i, t) in sig.iter().enumerate() {
        match t.kind {
            Tk::Open(_) => stack.push(i),
            Tk::Close(_) => {
                if let Some(o) = stack.pop() {
                    close_of[o] = i;
                }
            }
            _ => {}
        }
    }
    // A macro call's tokens (`m!(..)`, `m![..]`, `m!{..}`) and an
    // attribute's (`#[..]`, `#![..]`) are theirs.
    // Inside a macro's `(..)` / `[..]` arguments only a range bound's
    // parens go -- the ones the converter isolated, so the macro gets back
    // the tokens the Rust had; a brace body (a DSL) is not touched at all.
    let mut skip = vec![false; n];
    let mut in_macro_args = vec![false; n];
    for i in 0..n {
        let mac = matches!(sig[i].kind, Tk::Open(_)) && i >= 2 && is_punct(sig[i - 1], "!") && sig[i - 2].kind == Tk::Ident;
        let attr = matches!(sig[i].kind, Tk::Open('['))
            && i > 0
            && (sig[i - 1].kind == Tk::Hash || (is_punct(sig[i - 1], "!") && i > 1 && sig[i - 2].kind == Tk::Hash));
        if (mac || attr) && close_of[i] != usize::MAX {
            let args = mac && !attr && !matches!(sig[i].kind, Tk::Open('{'));
            for k in i..=close_of[i] {
                if args {
                    in_macro_args[k] = true;
                } else {
                    skip[k] = true;
                }
            }
        }
    }
    // Is the inside `a..=b` (inclusive) one postfix chain?
    let chain = |a: usize, b: usize| -> bool {
        if a > b {
            return false;
        }
        // A literal leading a chain (`(1).max(2)`) keeps its parens: `1.` is
        // a float's start.
        if b > a && matches!(sig[a].kind, Tk::Int | Tk::Float) {
            return false;
        }
        let mut j = match sig[a].kind {
            Tk::Open('(') | Tk::Open('[') => {
                let c = close_of[a];
                if c == usize::MAX || c > b {
                    return false;
                }
                c
            }
            // A macro call is an atom: `format!(..)`.
            _ if is_name(sig[a]) && a + 2 <= b && is_punct(sig[a + 1], "!") && matches!(sig[a + 2].kind, Tk::Open(_)) => {
                let c = close_of[a + 2];
                if c == usize::MAX || c > b {
                    return false;
                }
                c
            }
            _ if is_name(sig[a]) || is_literal(sig[a]) => a,
            _ => return false,
        };
        while j < b {
            let nx = sig[j + 1];
            match nx.kind {
                Tk::Open('(') | Tk::Open('[') => {
                    let c = close_of[j + 1];
                    if c == usize::MAX || c > b {
                        return false;
                    }
                    j = c;
                }
                Tk::TupleIdx => j += 1,
                Tk::LArrow | Tk::Dot | Tk::PathSep => {
                    if j + 2 > b {
                        return false;
                    }
                    let a2 = sig[j + 2];
                    if is_name(a2) || a2.kind == Tk::Int || a2.is_kw("await") {
                        j += 2;
                    } else if a2.kind == Tk::Lt && nx.kind == Tk::PathSep {
                        // `::<T>`
                        let mut d = 0i32;
                        let mut k = j + 2;
                        loop {
                            if k > b {
                                return false;
                            }
                            match sig[k].kind {
                                Tk::Lt => d += 1,
                                Tk::Gt => {
                                    d -= 1;
                                    if d == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            k += 1;
                        }
                        j = k;
                    } else {
                        return false;
                    }
                }
                Tk::Punct if nx.text == "?" => j += 1,
                _ => return false,
            }
        }
        j == b
    };
    // The group each token sits directly in.
    let mut inside = vec![usize::MAX; n];
    {
        let mut st: Vec<usize> = Vec::new();
        for i in 0..n {
            if let Some(&top) = st.last() {
                inside[i] = top;
            }
            match sig[i].kind {
                Tk::Open(_) => st.push(i),
                Tk::Close(_) => {
                    st.pop();
                    inside[i] = st.last().copied().unwrap_or(usize::MAX);
                }
                _ => {}
            }
        }
    }
    // A call's or a method call's argument list: a `(` after a name, `)` or
    // a generic list's `>`.
    let is_call_list = |o: usize| -> bool {
        o != usize::MAX
            && sig[o].kind == Tk::Open('(')
            && o > 0
            && (is_name(sig[o - 1]) || matches!(sig[o - 1].kind, Tk::Close(_) | Tk::Gt))
    };
    // The inside of `( .. )` at `o`..`c` is a struct literal: a path, perhaps
    // with generics, then `{ .. }` to the end.
    let literal_inside = |o: usize, c: usize| -> bool {
        c >= 2 && sig[c - 1].kind == Tk::Close('}') && ((o + 1)..(c - 1)).find(|&k| close_of[k] == c - 1).map_or(false, |b| {
            sig[b].kind == Tk::Open('{') && b > o + 1 && sig[(o + 1)..b].iter().all(|t| is_name(t) || matches!(t.kind, Tk::PathSep | Tk::Lt | Tk::Gt | Tk::Comma))
        })
    };
    // `o` stands in the head of an `if`, `while`, `match` or `for`: a keyword
    // of those before it at its own level, with no block opened between.
    let in_block_head = |o: usize| -> bool {
        let mut d = 0i32;
        let mut k = o;
        while k > 0 {
            k -= 1;
            match sig[k].kind {
                Tk::Close(_) => d += 1,
                Tk::Open(_) => {
                    if d == 0 {
                        return false;
                    }
                    d -= 1;
                }
                Tk::Semi if d == 0 => return false,
                _ if d == 0 && ["if", "while", "match", "for"].iter().any(|w| sig[k].is_kw(w)) => return true,
                _ => {}
            }
        }
        false
    };
    let mut removed: Vec<usize> = Vec::new(); // byte offsets of `(` and `)` to drop
    for o in 0..n {
        if sig[o].kind != Tk::Open('(') || skip[o] {
            continue;
        }
        let c = close_of[o];
        if c == usize::MAX || c == o + 1 {
            continue;
        }
        // A call's or a pattern's own list.
        if o > 0 {
            let p = sig[o - 1];
            let own_list = is_name(p)
                || p.is_kw("self")
                || p.is_kw("Self")
                || matches!(p.kind, Tk::Close(_))
                || (is_punct(p, "!") && o >= 2 && sig[o - 2].kind == Tk::Ident)
                || (p.kind == Tk::Gt && {
                    // `f::<T>(..)`: the `>` closes a turbofish.
                    let mut d = 0i32;
                    let mut k = o - 1;
                    let mut turbofish = false;
                    let mut generic_closed = false;
                    loop {
                        match sig[k].kind {
                            Tk::Gt => d += 1,
                            Tk::Lt => {
                                d -= 1;
                                if d == 0 {
                                    turbofish = k > 0 && sig[k - 1].kind == Tk::PathSep;
                                    generic_closed = k > 0 && (sig[k - 1].kind == Tk::Ident || sig[k - 1].kind == Tk::PathSep);
                                    break;
                                }
                            }
                            Tk::Open(_) | Tk::Close(_) | Tk::Semi => break,
                            _ => {}
                        }
                        if k == 0 {
                            break;
                        }
                        k -= 1;
                    }
                    // Any generic list's `>`, not only a turbofish's:
                    // `struct S<T>(T)`, `fn f<T>(x: T)`. A comparison's `>`
                    // has no `<` to match.
                    turbofish || generic_closed
                })
                || p.is_kw("fn")
                || p.is_kw("impl")
                || p.is_kw("dyn")
                // `pub(crate)`, `pub(super)`: a visibility's own list.
                || p.is_kw("pub");
            if own_list {
                continue;
            }
        }
        // One token inside, a name or a literal: `(v)[0]`, `x..(y)`, `g((a))`.
        // Parentheses only group (the user's ruling, 2026-12-01), and around
        // one token they group nothing.
        if c == o + 2 && (is_name(sig[o + 1]) || is_literal(sig[o + 1])) && !in_macro_args[o] && sig.get(c + 1).map_or(true, |t| t.kind != Tk::PathSep) {
            removed.push(sig[o].span.lo as usize);
            removed.push(sig[c].span.lo as usize);
            continue;
        }
        // A struct literal that is a receiver, `(P { x: 1 }).f()`, `.x`:
        // Rust needs no parens -- except in the head of an `if`, `while`,
        // `match` or `for`, where the literal's `{` would open the block
        // (2026-12-01, rustfmt then lays it out).
        if sig.get(c + 1).map_or(false, |t| t.text == "." || is_punct(t, "?")) && !in_macro_args[o] && literal_inside(o, c) && !in_block_head(o) {
            removed.push(sig[o].span.lo as usize);
            removed.push(sig[c].span.lo as usize);
            continue;
        }
        // `(self.f)(x)` calls the field; `::` after it is a path. A call's
        // result called, `(adder(2))(3)` -- Harsh's `(adder 2) 3` -- is
        // Rust's `adder(2)(3)`: a chain ending in a call needs no parens.
        if let Some(nx) = sig.get(c + 1) {
            if nx.kind == Tk::Open('(') && c >= 2 && sig[c - 1].kind == Tk::Close(')') && is_name(sig[o + 1]) && chain(o + 1, c - 1) && !in_macro_args[o] {
                removed.push(sig[o].span.lo as usize);
                removed.push(sig[c].span.lo as usize);
                continue;
            }
            if matches!(nx.kind, Tk::Open('(') | Tk::PathSep) {
                continue;
            }
        }
        let range_bound = (o > 0 && sig[o - 1].kind == Tk::DotDot) || sig.get(c + 1).map_or(false, |t| t.kind == Tk::DotDot);
        if in_macro_args[o] && !range_bound {
            continue;
        }
        // A struct literal as an item of an array or a tuple: Harsh isolates
        // it (the user's ruling, 2026-11-30 -- the bracket's commas and the
        // literal's are two kinds); Rust's braces already do, so the Rust
        // gets back the tokens it had.
        let literal_item = {
            let g = inside[o];
            let in_collection = g != usize::MAX && (sig[g].kind == Tk::Open('[') || (sig[g].kind == Tk::Open('(') && !is_call_list(g)));
            let starts = o > 0 && (o - 1 == g || sig[o - 1].kind == Tk::Comma);
            let ends_item = sig.get(c + 1).map_or(false, |t| matches!(t.kind, Tk::Comma | Tk::Close(']') | Tk::Close(')')));
            // The inside: a path, perhaps with generics, then `{ .. }` to the end.
            let brace = c >= 2 && sig[c - 1].kind == Tk::Close('}') && ((o + 1)..(c - 1)).find(|&k| close_of[k] == c - 1).map_or(false, |b| {
                sig[b].kind == Tk::Open('{') && b > o + 1 && sig[(o + 1)..b].iter().all(|t| is_name(t) || matches!(t.kind, Tk::PathSep | Tk::Lt | Tk::Gt | Tk::Comma))
            });
            in_collection && starts && ends_item && brace && !in_macro_args[o]
        };
        if literal_item {
            removed.push(sig[o].span.lo as usize);
            removed.push(sig[c].span.lo as usize);
            continue;
        }
        // A postfix chain binds tighter than any operator, so its parens
        // group nothing wherever it stands (the user's ruling, 2026-12-01:
        // no redundant parens either way of the round trip): `(a.b()) + 1`,
        // `-(v.len())`, `(x.y) as u8`. A call after it was handled above.
        if chain(o + 1, c - 1) {
            removed.push(sig[o].span.lo as usize);
            removed.push(sig[c].span.lo as usize);
        }
    }
    if removed.is_empty() {
        return;
    }
    removed.sort_unstable();
    removed.dedup();
    for &at in removed.iter().rev() {
        out.replace_range(at..(at + 1), "");
        for e in map.iter_mut() {
            if e.gen_lo as usize > at {
                e.gen_lo -= 1;
            }
            if e.gen_hi as usize > at {
                e.gen_hi -= 1;
            }
        }
    }
}

/// Does the `\` at `b` open a `match`'s arms -- a `match` at its own
/// level before it on the line, with no arm's `=>` between?
fn opens_match_arms(l: &[&Token], b: usize) -> bool {
    let mut d = 0i32;
    for k in (0..b).rev() {
        match l[k].kind {
            Tk::Close(_) => d += 1,
            Tk::Open(_) => {
                if d == 0 {
                    return false;
                }
                d -= 1;
            }
            Tk::FatArrow if d == 0 => return false,
            Tk::Backslash if d == 0 => return false,
            Tk::Ident if d == 0 && l[k].is_kw("match") => return true,
            _ => {}
        }
    }
    false
}

/// An empty item body, `Header\ ()` (the user's ruling, 2026-11-29): `\`
/// declares the body inline and `()` says it is empty, so nothing on the
/// next line can be taken for it -- the bare header's weakness. Rewritten to
/// `{}` before anything reads the file, padded to the same length so every
/// position (and the source map) stays where it was. Only at the end of a
/// line whose item is `impl`, `trait`, `struct`, `enum`, `union`, `mod` or
/// `extern` (after attributes, `pub`, `pub(..)`, `unsafe`); a bare `struct S`
/// stays a unit struct, `mod m` a module file -- `\ ()` is the way to write
/// `struct S {}` and `mod m {}`.
pub fn empty_item_bodies(src: &str) -> String {
    if !src.contains('\\') {
        return src.to_string();
    }
    let Ok(toks) = crate::lex::lex(src) else { return src.to_string() };
    let sig: Vec<&Token> = toks.iter().filter(|t| !t.is_comment()).collect();
    let mut edits: Vec<(usize, usize)> = Vec::new(); // (lo, hi) of `\ ()`
    let mut i = 0;
    while i < sig.len() {
        // One physical line's tokens.
        let line = sig[i].line;
        let mut j = i;
        while j < sig.len() && sig[j].line == line {
            j += 1;
        }
        let l = &sig[i..j];
        if l.len() >= 4 {
            let n = l.len();
            let tail = l[n - 3].kind == Tk::Backslash && l[n - 2].kind == Tk::Open('(') && l[n - 1].kind == Tk::Close(')');
            // The item keyword, after attributes and modifiers.
            let mut k = 0;
            while k < n && l[k].kind == Tk::Hash {
                // `#[..]` on the same line
                let mut d = 0i32;
                k += 1;
                while k < n {
                    match l[k].kind {
                        Tk::Open(_) => d += 1,
                        Tk::Close(_) => {
                            d -= 1;
                            if d == 0 {
                                k += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
            }
            loop {
                if k < n && (l[k].is_kw("pub") || l[k].is_kw("unsafe") || l[k].is_kw("default")) {
                    k += 1;
                    if k < n && l[k - 1].is_kw("pub") && l[k].kind == Tk::Open('(') {
                        while k < n && l[k].kind != Tk::Close(')') {
                            k += 1;
                        }
                        k += 1;
                    }
                    continue;
                }
                break;
            }
            let item = k < n && ["impl", "trait", "struct", "enum", "union", "mod", "extern"].iter().any(|w| l[k].is_kw(w));
            if tail && item && k < n - 3 {
                edits.push((l[n - 3].span.lo as usize, l[n - 1].span.hi as usize));
            } else if !item {
                // A literal or a pattern with no fields, `P\ ()` anywhere in
                // an expression (2026-11-30): Rust's `P {}`, spelled as the
                // empty item body is. A `match v\ () =>` is the arms opener
                // followed by the unit pattern, and is left alone.
                for b in 1..n.saturating_sub(2) {
                    if l[b].kind == Tk::Backslash
                        && l[b - 1].kind == Tk::Ident
                        && l[b - 1].text.chars().next().map_or(false, |c| c.is_uppercase())
                        && l[b + 1].kind == Tk::Open('(')
                        && l[b + 2].kind == Tk::Close(')')
                        && !opens_match_arms(l, b)
                    {
                        edits.push((l[b].span.lo as usize, l[b + 2].span.hi as usize));
                    }
                }
            }
        }
        i = j;
    }
    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = src.to_string();
    for (lo, hi) in edits.into_iter().rev() {
        // ` {}` as Rust writes it, when the `\` was tight to the header.
        let spaced = lo > 0 && out.as_bytes()[lo - 1] == b' ';
        let body = if spaced || hi - lo < 3 { "{}" } else { " {}" };
        let pad = " ".repeat(hi - lo - body.len());
        out.replace_range(lo..hi, &format!("{body}{pad}"));
    }
    out
}
