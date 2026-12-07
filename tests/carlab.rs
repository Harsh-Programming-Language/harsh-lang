// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What converting CarLab found (its HARSH-ISSUES.md, 2026-11-29: C1-C3,
//! F1-F3) and the rulings of that day, with the round-trip findings R1-R2:
//! one test each, so they stay fixed.

fn t(src: &str) -> Result<String, String> {
    harsh_lang::driver::transpile_str(src).map_err(|e| e.to_string())
}

fn from(rust: &str) -> String {
    harsh_lang::unbrace::convert(rust).expect("convert")
}

fn flat(s: &str) -> String {
    s.split_whitespace().collect()
}

/// C2: a struct literal after `return` is a literal like any other.
#[test]
fn c2_a_literal_after_return_converts() {
    let h = from("struct P { x: i32, y: i32 }\nfn f(b: bool) -> P {\n    if b {\n        return P { x: 1, y: 2 };\n    }\n    P { x: 0, y: 0 }\n}\n");
    assert!(!h.contains('{'), "{h}");
    let r = t(&h).unwrap();
    assert!(flat(&r).contains("returnP{x:1,y:2,}"), "{r}");
}

/// C2b: `break` takes its value bare, as `return` does.
#[test]
fn c2b_break_takes_a_literal_bare() {
    let r = t("struct P\n    x: i32\n    y: i32\nfn f$ -> P:\n    let p = loop:\n        break P\\ x = 3, y = 4\n    p\n").unwrap();
    assert!(flat(&r).contains("breakP{x:3,y:4,}"), "{r}");
    let h = from("struct P { x: i32 }\nfn f() -> P {\n    loop {\n        break P { x: 3 };\n    }\n}\n");
    assert!(!h.contains('{'), "{h}");
    t(&h).unwrap();
}

fn from_formatted(rust: &str) -> String {
    harsh_lang::driver::convert_str_warned(rust).expect("convert").0
}

/// C2's layout, reversed by the user's ruling of 2026-12-01: a bare
/// `return` or `break` returns nothing, so the value stays on its line -- a
/// literal's fields one unit past its name, a chain's arrows under its first
/// arrow (one unit past a long receiver), a block value's body relative to
/// its own header. A deeper line after a bare `return` is an error for every
/// tool, `hrs fmt` included.
#[test]
fn c2_the_value_stays_on_the_return_line() {
    let h = from_formatted("struct P { x: i32, y: i32, z: i32 }\nfn f(b: bool) -> P {\n    if b {\n        return P {\n            x: 1,\n            y: 2,\n            z: 3,\n        };\n    }\n    loop {\n        break P { x: 1, y: 2, z: 3 };\n    }\n}\n");
    assert!(h.contains("        return P\\\n                   x = 1\n"), "{h}");
    assert!(h.contains("        break P\\\n                  x = 1\n"), "{h}");
    let src = "struct P\n    x: i32\n    y: i32\n    z: i32\nfn f (b: bool) (v: &Vec<i32>) (k: u8) -> i32:\n    if b:\n        return v <- iter$ <- filter (|n| **n > 10) <- map (|n| n * 2) <- sum$\n    if k > 1:\n        return very_long_item_name_for_the_values <- iter$ <- filter (|n| **n > 10) <- sum$\n    return if k > 3: v <- iter$ <- copied$ <- max$ <- unwrap_or 0 else: v <- iter$ <- copied$ <- min$ <- unwrap_or 0\n";
    let out = harsh_lang::fmt::format(src);
    assert!(out.contains("        return v <- iter$\n                 <- filter (|n| **n > 10)\n"), "{out}");
    assert!(out.contains("        return very_long_item_name_for_the_values\n                   <- iter$\n"), "{out}");
    assert!(out.contains("    return if k > 3: v <- iter$ <- copied$ <- max$ <- unwrap_or 0\n           else: v"), "{out}");
    assert_eq!(harsh_lang::fmt::format(&out), out, "formats once");
    // A bare `return` with a deeper line after it: refused, by every tool.
    let bad = "fn f (v: &Vec<i32>) -> i32:\n    return\n        v <- iter$ <- sum$\n";
    let e = t(bad).unwrap_err();
    assert!(e.contains("`return` alone returns nothing"), "{e}");
    assert_eq!(harsh_lang::fmt::format(bad), bad, "hrs fmt leaves it as written");
    let e = t("fn f$:\n    'a: loop:\n        break 'a\n            5\n").unwrap_err();
    assert!(e.contains("`break` alone breaks with nothing"), "{e}");
    // A bare `return` followed by a line at its own level is fine.
    t("fn f (n: i32):\n    if n > 0:\n        return\n    println! \"x\"\n").unwrap();
}

/// C3 (the user's rule, 2026-11-29): a range bound that is not an atom is
/// isolated, at either end, with `..` or `..=`; an operator bound and an atom
/// stay bare. The Rust keeps its meaning (the parens are Rust's too).
#[test]
fn c3_a_range_bound_that_is_not_an_atom_is_isolated() {
    let cases = [
        ("&v[a.len().min(1)..]", "&v[(a <- len$ <- min 1)..]"),
        ("&v[g(n)..]", "&v[(g n)..]"),
        ("&v[g(n)..g(n)]", "&v[(g n)..(g n)]"),
        ("&v[n..g(n)]", "&v[n..(g n)]"),
        ("(0..=g(n))", "(0..=(g n))"),
        ("&v[a.len()..]", "&v[(a <- len$)..]"),
        ("&v[a.len().min(1)..a.len()]", "&v[(a <- len$ <- min 1)..(a <- len$)]"),
        ("&v[n + 1..]", "&v[(n + 1)..]"),
        ("&v[n..]", "&v[n..]"),
        ("&v[..]", "&v[..]"),
        ("&v[1..usize::MAX]", "&v[1..usize.MAX]"),
    ];
    for (rust, harsh) in cases {
        let src = format!("fn g(x: usize) -> usize {{ x }}\nfn f(v: &[u8], a: Vec<u8>, n: usize) {{\n    let _r = {rust};\n}}\n");
        let h = from(&src);
        assert!(h.contains(&format!("let _r = {harsh}\n")), "{rust}: {h}");
        let r = t(&h).unwrap();
        let strip = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '(' && *c != ')').collect::<String>();
        assert!(strip(&r).contains(&strip(rust)), "{rust} came back as {r}");
    }
    // Not ranges: a struct's base and a rest pattern are left as written.
    let h = from("#[derive(Default)]\nstruct P { x: i32, y: i32 }\nfn f(q: P) -> i32 {\n    let p = P { x: 1, ..Default::default() };\n    let P { x, .. } = q;\n    p.y + x\n}\n");
    assert!(!h.contains("..(Default"), "{h}");
    t(&h).unwrap();
}

/// The Rust `hrs` writes carries no parentheses Rust does not need (the
/// user's ruling, 2026-11-29: rustc kept flagging them): a group holding one
/// postfix chain loses them; a call's list, a field called as a function,
/// an operator inside, a tuple, the unit value and a macro's tokens keep
/// theirs.
#[test]
fn parens_rust_does_not_need_are_dropped() {
    let r = t("struct S\n    f: fn (u8) -> u8\n    v: Vec<u8>\nstruct Wrap<T> (T)\nfn g (x: u8) -> u8:\n    x\nfn h (s: &S) (n: usize) -> u8:\n    let a = (s <- v <- len$)\n    let r = &s <- v[(g 1 <- into$)..]\n    let b = (s <- f) 3\n    let c = (n + 1)\n    let d = ((), n)\n    let e = Wrap 1\n    println! \"{}\" (s <- v <- len$)\n    g (a as u8)\n").unwrap();
    let f = flat(&r);
    assert!(f.contains("leta=s.v.len();"), "{r}");
    assert!(f.contains("&s.v[g(1).into()..]"), "{r}");
    assert!(f.contains("letb=(s.f)(3);"), "a field called keeps its parens: {r}");
    assert!(f.contains("letc=(n+1);") || f.contains("letc=n+1;"), "{r}");
    assert!(f.contains("letd=((),n);"), "{r}");
    assert!(f.contains("structWrap<T>(T);"), "a tuple struct's list: {r}");
    assert!(f.contains("println!(\"{}\",(s.v.len()))") || f.contains("println!(\"{}\",s.v.len())"), "{r}");
}

/// R1 (the user's ruling, 2026-11-29): an empty item body is `\ ()` -- the
/// next item can never be taken for it. Both ways; a bare `struct S` stays a
/// unit struct and a bare `mod m` a module file, as before.
#[test]
fn r1_an_empty_item_body_is_backslash_unit() {
    let rust = "trait Marker {}\nimpl<T: Clone> Marker for T {}\n\n// The next item.\nfn g() {}\nstruct Unit;\nstruct Braced {}\nunsafe impl Send for Braced {}\nmod inner {}\nenum Never {}\nextern \"C\" {}\n";
    let h = from(rust);
    for line in ["trait Marker\\ ()", "impl<T: Clone> Marker for T\\ ()", "struct Unit\n", "struct Braced\\ ()", "unsafe impl Send for Braced\\ ()", "mod inner\\ ()", "enum Never\\ ()", "extern \"C\"\\ ()"] {
        assert!(h.contains(line), "{line}\n{h}");
    }
    assert!(h.contains("\n// The next item.\nfn g$"), "the next item stays outside: {h}");
    let back = t(&h).unwrap();
    let toks = |s: &str| harsh_lang::lex::lex_rust(s).unwrap().into_iter().filter(|t| !t.is_comment()).map(|t| t.text).collect::<Vec<_>>();
    assert_eq!(toks(&back), toks(&rust.replace("fn g() {}", "fn g() { () }")), "{back}");
    // The bare forms keep their meaning.
    let r = t("struct U\nmod f\nimpl Clone for U\\ ()\n").unwrap();
    assert!(flat(&r).contains("structU;") && flat(&r).contains("modf;") && flat(&r).contains("implCloneforU{}"), "{r}");
}

/// Two blocks closing on one line, `value += 1))` (a logic error until
/// 2026-11-30: the outer `)` stayed inside the inner statement and the
/// braces came out in the wrong order). Moving parens never changes meaning.
#[test]
fn two_blocks_close_on_one_line() {
    let src = "use std.thread\n\nfn main$:\n    let data = vec! 1 2 3 4\n    let r = &data\n    thread.scope (|s|:\n                      let h = s <- spawn (move || r <- iter$ <- sum.<i32>$)\n                      let _ = s <- spawn (move ||:\n                                              println! \"{}\" (r <- len$)))\n    println! \"done\"\n";
    let r = flat(&t(src).unwrap());
    assert!(r.contains("println!(\"{}\",r.len())});});println!(\"done\")"), "{r}");
    // The same with the `)` on lines of their own: the same Rust.
    let own = "use std.thread\n\nfn main$:\n    let data = vec! 1 2 3 4\n    let r = &data\n    thread.scope (|s|:\n                      let h = s <- spawn (move || r <- iter$ <- sum.<i32>$)\n                      let _ = s <- spawn (move ||:\n                                              println! \"{}\" (r <- len$))\n                      ())\n    println! \"done\"\n";
    assert!(flat(&t(own).unwrap()).contains("});});"));
}

fn fmt_ok(src: &str, want: &str) {
    let got = harsh_lang::fmt::format(src);
    assert_eq!(got, want, "\n{got}");
    assert_eq!(harsh_lang::fmt::format(&got), got, "a second run changed it");
    // As Rule 0 compares: a comma right before `}` or `]` means nothing, and
    // an arm's one-expression block is the arm written bare.
    let norm = |s: String| {
        let v = harsh_lang::fmt::bare_arms(harsh_lang::lex::lex_rust(&s).unwrap().into_iter().filter(|t| !t.is_comment()).map(|t| t.text).collect());
        v.iter().enumerate().filter(|(k, t)| !(*t == "," && v.get(k + 1).map_or(false, |n| n == "}" || n == "]"))).map(|(_, t)| t.clone()).collect::<Vec<_>>()
    };
    // The input may be old code, which `hrs fmt` reads as 0.9 did.
    let before = harsh_lang::layout::with_legacy(|| t(src)).unwrap();
    assert_eq!(norm(t(&got).unwrap()), norm(before), "rule 0");
}

/// F1 (corrected 2026-11-30): a split call puts every argument beneath it,
/// the first included; an argument spanning lines forces the split; `else:`
/// under its `if`; the `)` ends the argument it isolates, and the next
/// argument goes under the one before. CarLab's file, as written, with
/// `else:` under `(`, and already formatted.
#[test]
fn f1_every_argument_beneath_and_the_paren_ends_its_argument() {
    for src in ["struct E\n    ignition: bool\n    level: u8\nimpl E\n    fn status (&self) -> String:\n        if self <- level > 0:\n            format! \"ignition {}, level {}\"\n                (if self <- ignition:\n                     \"on\"\n                 else:\n                     \"off\"\n                )\n                (self <- level)\n        else:\n            String.new$\n", "struct E\n    ignition: bool\n    level: u8\nimpl E\n    fn status (&self) -> String:\n        if self <- level > 0:\n            format! \"ignition {}, level {}\"\n                (if self <- ignition:\n                     \"on\"\n                else:\n                     \"off\"\n                )\n                (self <- level)\n        else:\n            String.new$\n", "struct E\n    ignition: bool\n    level: u8\nimpl E\n    fn status (&self) -> String:\n        if self <- level > 0:\n            format!\n                \"ignition {}, level {}\"\n                (if self <- ignition:\n                     \"on\"\n                 else:\n                     \"off\")\n                (self <- level)\n        else:\n            String.new$\n"] {
        fmt_ok(src, "struct E\n    ignition: bool\n    level: u8\nimpl E\n    fn status (&self) -> String:\n        if self <- level > 0:\n            format!\n                \"ignition {}, level {}\"\n                (if self <- ignition:\n                     \"on\"\n                 else:\n                     \"off\")\n                (self <- level)\n        else:\n            String.new$\n");
    }
}

/// R2/F2 (2026-11-30): a block argument's body goes one unit past its own
/// header -- past `|s|`, past `||` (`move` is a modifier) -- at every depth;
/// the paren block stays with its `=`; the `)`s end the body's last line.
#[test]
fn a_block_argument_body_is_one_unit_past_its_own_header() {
    fmt_ok("use std.thread\n\nfn main$:\n    let mut value = 0\n    let items = vec! 1 2 3 4\n    let r = &items\n    thread.scope (|s|:\n        let _ = s <- spawn (move ||:\n            println! \"worker sees {} items\" (r <- len$)\n            value += 1\n        )\n    )\n    println! \"{}\" value\n", "use std.thread\n\nfn main$:\n    let mut value = 0\n    let items = vec! 1 2 3 4\n    let r = &items\n    thread.scope (|s|:\n                      let _ = s <- spawn (move ||:\n                                                   println! \"worker sees {} items\" (r <- len$)\n                                                   value += 1))\n    println! \"{}\" value\n");
}

/// Tuples, arrays and `use` groups (the user's rulings, 2026-11-30): spaces
/// inside the brackets, the opener with the first item, items under it, the
/// closer ending the last; a `use` group on one line while it fits, folded
/// under the path's first dot when it does not. Isolation parens stay
/// tight, and a `)` after a line comment stays alone.
#[test]
fn tuples_arrays_and_use_groups() {
    let src = "use std.collections.(\n        BTreeMap,\n        HashSet,\n    )\nuse std.collections.hash_map.(Entry, HashMap, DefaultHasher, RandomState, OccupiedEntry)\n\nfn main$:\n    let t =\n        (\n            \"longvalues\",\n            12,\n            \"relatively long\"\n        )\n    let xs = [1,2,3,4]\n    let a = xs[0]\n    let u =\n        f (\n            2 // the last\n        )\n    println! \"{:?} {}\" t (xs <- len$)\n";
    let want = "use std.collections.( BTreeMap, HashSet, )\nuse std.collections.hash_map\n       .( Entry,\n          HashMap,\n          DefaultHasher,\n          RandomState,\n          OccupiedEntry )\n\nfn main$:\n    let t =\n        ( \"longvalues\",\n          12,\n          \"relatively long\" )\n    let xs = [ 1, 2, 3, 4 ]\n    let a = xs[0]\n    let u =\n        f (2 // the last\n        )\n    println! \"{:?} {}\" t (xs <- len$)\n";
    fmt_ok(src, want);
}

/// Isolation parens belong to the argument they isolate (2026-11-30): a
/// `(` never ends a line after its callee. A short callee takes its
/// argument on its line; a long one sends the `(` down with it.
#[test]
fn an_opening_paren_goes_with_its_argument() {
    let head = "trait Each\n    fn each (&self) (f: fn (i32) -> i32) -> Vec<i32>\n    fn apply_this_function_to_every_element_of_it (&self) (f: fn (i32) -> i32) -> Vec<i32>\n\n";
    let src = format!("{head}fn main$:\n    let v = vec! 1 2 3\n    let a = v <- each (\n        |n|:\n            n * 2\n    )\n    let w = v <- apply_this_function_to_every_element_of_it (\n        |n|:\n            let k = n * 2\n            k + 1\n    )\n");
    let want = format!("{head}fn main$:\n    let v = vec! 1 2 3\n    let a = v <- each (|n|:\n                           n * 2)\n    let w = v <- apply_this_function_to_every_element_of_it\n                     (|n|:\n                          let k = n * 2\n                          k + 1)\n");
    fmt_ok(&src, &want);
}

/// A literal inside an array or a tuple is isolated (the user's ruling,
/// 2026-11-30): the bracket's commas and the literal's are two kinds. The
/// converter isolates the last one too, and the Rust gets back the tokens
/// it had. Unisolated, it is a syntax error for every tool: `hrs fmt` does
/// not choose a meaning for the author (the user's separation: layout is
/// `hrs fmt`'s, meaning is not).
#[test]
fn a_literal_in_an_array_is_isolated() {
    let rust = "#[derive(Debug)]\nstruct Arm { m: i32, n: i32 }\n\nfn main() {\n    let a = [Arm { m: 1, n: 2 }];\n    let b = [Arm { m: 1, n: 2 }, Arm { m: 3, n: 4 }];\n    println!(\"{:?} {:?}\", a, b);\n}\n";
    let h = from_formatted(rust);
    assert!(h.contains("let a = [(Arm\\ m = 1, n = 2)]"), "{h}");
    assert!(h.contains("let b = [ (Arm\\ m = 1, n = 2), (Arm\\ m = 3, n = 4) ]"), "{h}");
    assert_eq!(flat(&t(&h).unwrap()).replace(",}", "}"), flat(rust).replace(",}", "}").replace(";}", "}"));
    let old = "enum E\n    A\n    P\n        x: i32\n        y: i32\n\nfn main$:\n    let v =\n        [ E.A,\n          E.P\\ x = 1, y = 2, ]\n    println! \"{}\" (v <- len$)\n";
    assert!(t(old).is_err(), "accepted:\n{old}");
    assert_eq!(harsh_lang::fmt::format(old), old, "hrs fmt chose a meaning");
}

/// A closure whose body spans lines, inside a struct literal written over
/// several lines, is a block like anywhere else: Harsh has no braces over
/// several lines (found 2026-11-30; `hrs-from` wrote `(|&x| { // ..` /
/// `x > 4 })`, which `hrs` refuses). A one-line block keeps its braces.
#[test]
fn a_closure_block_in_a_literal_field_converts_to_a_block() {
    let rust = "struct Frame {\n    first: Option<usize>,\n    tag: String,\n}\n\nfn main() {\n    let v = vec![1, 5, 8];\n    let open = true;\n    let f = Frame {\n        first: v.iter().position(|&x| {\n            // the first big one\n            x > 4\n        }),\n        tag: if open { \"(\" } else { \")\" }.to_string(),\n    };\n    println!(\"{:?} {}\", f.first, f.tag);\n}\n";
    let h = from(rust);
    assert!(h.contains("(|&x|:"), "{h}");
    assert!(!h.contains("{ //"), "{h}");
    let r = t(&h).unwrap();
    assert!(flat(&r).contains("position(|&x|{//thefirstbigonex>4})"), "{r}");
    assert!(flat(&r).contains("tag:ifopen{\"(\"}else{\")\"}.to_string()"), "{r}");
    assert!(h.contains("tag = if open {"), "a one-line block keeps its braces:\n{h}");
}

/// Rule 4 (the user's, 2026-11-29): a one-line `if c: a else: b` that is
/// too long goes on two lines, the `else` under its `if`; an `if` value goes
/// on its own line first; a short one stays as written.
#[test]
fn a_long_inline_if_goes_on_two_lines() {
    let src = "fn describe (n: i32) -> String:\n    if n > 100: String.from \"a really big number, bigger than a hundred\" else: String.from \"a modest number\"\n\nfn label (n: i32) -> &'static str:\n    let l = if n > 100: \"a really big number, bigger than a hundred\" else: \"a modest number of things\"\n    l\n\nfn short (n: i32) -> i32:\n    let s = if n > 0: 1 else: 2\n    s\n";
    let want = "fn describe (n: i32) -> String:\n    if n > 100: String.from \"a really big number, bigger than a hundred\"\n    else: String.from \"a modest number\"\n\nfn label (n: i32) -> &'static str:\n    let l =\n        if n > 100: \"a really big number, bigger than a hundred\"\n        else: \"a modest number of things\"\n    l\n\nfn short (n: i32) -> i32:\n    let s = if n > 0: 1 else: 2\n    s\n";
    fmt_ok(src, want);
}

/// F2 (the user's ruling, 2026-11-29): a closure whose body is a literal
/// keeps it on the call's line, tight, `<- map (|c| Dtc\`, its fields one
/// unit past `Dtc`, the `)` ending the last field. Nested chains: a chain on
/// a block's header line counts its tail's links, so three links go
/// vertical there too.
#[test]
fn f2_a_closures_literal_and_the_chain_around_it() {
    let head = "struct Dtc\n    code: String\n    level: u8\n\nfn main$:\n    let codes = vec! \"P0300\" \"P0420\"\n";
    let src = format!("{head}    let dtcs: Vec<Dtc> = codes <- iter$ <- map (|c|\n        Dtc\\\n            code = c <- to_string$\n            level = 2\n    ) <- collect$\n");
    let want = format!("{head}    let dtcs: Vec<Dtc> =\n        codes <- iter$\n              <- map (|c| Dtc\\\n                              code = c <- to_string$\n                              level = 2)\n              <- collect$\n");
    fmt_ok(&src, &want);
    let src = "fn main$:\n    let items = vec! 1 2 3 4\n    let total: i32 = items <- iter$ <- map (|x|:\n        x * 1\n    ) <- sum$\n";
    let want = "fn main$:\n    let items = vec! 1 2 3 4\n    let total: i32 =\n        items <- iter$\n              <- map (|x|:\n                          x * 1)\n              <- sum$\n";
    fmt_ok(src, want);
}

/// The recursion check (2026-11-30): the rules nested in one another. A long
/// one-line tuple goes one item per line and the call inside it splits; a
/// link after a turbofish call gets its own line; rule 4 holds for an `if`
/// that is a closure's body; a field whose chain spans lines makes its
/// literal vertical; an old `else:` is rewritten. Then (c02, c05, c07): a
/// literal argument too long goes vertical; an arm's long value goes to a
/// fresh line one step in; rule 4's two lines still too long take block
/// form, and a short callee keeps its literal on its line.
#[test]
fn the_rules_hold_nested() {
    for (src, want) in [
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a tuple holding a closure block and a split call\n    let n = 3\n    let t = ( (|x: i32|: x * 2 + n), format! \"{} and {}\" \"a long enough string to split\" (if n > 2: \"big\" else: \"small\") )\n    println! \"{} {}\" ((t.0) 4) (t.1)\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a tuple holding a closure block and a split call\n    let n = 3\n    let t =\n        ( (|x: i32|: x * 2 + n),\n          format!\n              \"{} and {}\"\n              \"a long enough string to split\"\n              (if n > 2: \"big\" else: \"small\") )\n    println! \"{} {}\" ((t.0) 4) (t.1)\n"),
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a literal field holding a long chain and an if value\n    let words = vec! \"alpha\" \"beta\" \"gamma\"\n    let c = Card\\ id = 7, title = words <- iter$ <- map (|w| w <- to_uppercase$) <- collect.<Vec<String>>$ <- join \"-\"\n    println! \"{:?}\" c\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a literal field holding a long chain and an if value\n    let words = vec! \"alpha\" \"beta\" \"gamma\"\n    let c =\n        Card\\\n            id = 7\n            title =\n                words <- iter$\n                      <- map (|w| w <- to_uppercase$)\n                      <- collect.<Vec<String>>$\n                      <- join \"-\"\n    println! \"{:?}\" c\n"),
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a closure body holding a long inline if (rule 4 inside a group)\n    let v = vec! 1 2 30\n    let s: Vec<String> = v <- iter$ <- map (|n|: if *n > 10: format! \"{} is a really big number indeed\" n else: format! \"{} is small\" n) <- collect$\n    println! \"{:?}\" s\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a closure body holding a long inline if (rule 4 inside a group)\n    let v = vec! 1 2 30\n    let s: Vec<String> =\n        v <- iter$\n          <- map (|n|:\n                      if *n > 10: format! \"{} is a really big number indeed\" n\n                      else: format! \"{} is small\" n)\n          <- collect$\n    println! \"{:?}\" s\n"),
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // an if value whose branches are blocks holding chains\n    let names = vec! \"a\" \"b\"\n    let joined = if names <- is_empty$:\n        String.from \"none\"\n    else:\n        names <- iter$ <- map (|s| s <- to_uppercase$) <- collect.<Vec<String>>$ <- join \", \"\n    println! \"{}\" joined\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // an if value whose branches are blocks holding chains\n    let names = vec! \"a\" \"b\"\n    let joined =\n        if names <- is_empty$:\n            String.from \"none\"\n        else:\n            names <- iter$\n                  <- map (|s| s <- to_uppercase$)\n                  <- collect.<Vec<String>>$\n                  <- join \", \"\n    println! \"{}\" joined\n"),
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // an array of literals inside a call argument\n    let cards = vec! (Card\\ id = 1, title = String.from \"one\") (Card\\ id = 2, title = String.from \"two, a much longer title than the first\")\n    println! \"{:?}\" (cards <- len$)\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // an array of literals inside a call argument\n    let cards =\n        vec!\n            (Card\\ id = 1, title = String.from \"one\")\n            (Card\\\n                 id = 2\n                 title = String.from \"two, a much longer title than the first\")\n    println! \"{:?}\" (cards <- len$)\n"),
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a match arm whose value is a long inline if and a split call\n    let n = 12\n    let s = match n % 3\\\n        0 => if n > 10: String.from \"a multiple of three, and large as well\" else: String.from \"a small multiple\"\n        _ => format! \"{} leaves a remainder of {} when divided by three\" n (n % 3)\n    println! \"{}\" s\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a match arm whose value is a long inline if and a split call\n    let n = 12\n    let s =\n        match n % 3\\\n            0 =>\n                if n > 10:\n                    String.from \"a multiple of three, and large as well\"\n                else:\n                    String.from \"a small multiple\"\n            _ =>\n                format!\n                    \"{} leaves a remainder of {} when divided by three\"\n                    n\n                    (n % 3)\n    println! \"{}\" s\n"),
        ("#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a split call whose argument is a literal, inside an if value\n    let big = true\n    let c = if big: wrap (Card\\ id = 9, title = String.from \"a card with a title long enough to wrap\") else: wrap (Card\\ id = 0, title = String.new$)\n    println! \"{:?}\" c\n", "#[derive Debug Clone]\nstruct Card\n    id: u32\n    title: String\n\nfn wrap (c: Card) -> Card: c\n\nfn main$:\n    // a split call whose argument is a literal, inside an if value\n    let big = true\n    let c =\n        if big:\n            wrap (Card\\\n                      id = 9\n                      title = String.from \"a card with a title long enough to wrap\")\n        else:\n            wrap (Card\\ id = 0, title = String.new$)\n    println! \"{:?}\" c\n"),
    ] {
        fmt_ok(src, want);
    }
}

/// `P\ ()` is the literal and the pattern with no fields, as `struct P\ ()`
/// is the item with no body (2026-11-30); the converter writes it for Rust's
/// `P {}` and keeps the blank line after an empty item.
#[test]
fn an_empty_literal_is_backslash_unit() {
    let r = t("#[derive PartialEq]\nstruct E\\ ()\nfn f$ -> E:\n    E\\ ()\nfn main$:\n    let v = vec! (E\\ ()) (E\\ ())\n    let same = f$ == E\\ ()\n    match f$\\\n        E\\ () => println! \"{} {}\" (v <- len$) same\n").unwrap();
    let flat_r = flat(&r);
    assert!(flat_r.contains("fnf()->E{E{}}"), "{r}");
    assert!(flat_r.contains("vec!(E{},E{})") && flat_r.contains("f()==E{}") && flat_r.contains("E{}=>"), "{r}");
    let h = from("#[derive(PartialEq)]\nstruct E {}\n\nfn main() {\n    let e = E {};\n    match e {\n        E {} => {}\n    }\n}\n");
    assert!(h.contains("struct E\\ ()\n\nfn main$:\n"), "{h}");
    assert!(h.contains("let e = E\\ ()\n") && h.contains("E\\ () =>"), "{h}");
    // `match v\ () =>` is the arms opener and the unit pattern, unchanged.
    let r = t("fn main$:\n    match ()\\ () => println! \"unit\"\n").unwrap();
    assert!(flat(&r).contains("match(){()=>"), "{r}");
}

/// `unit$` among a call's arguments is one argument: the long-call rule saw
/// the call end there (2026-11-30).
#[test]
fn a_unit_call_is_one_argument_of_a_long_call() {
    let src = "fn main$:\n    println! \"{} {} {} {} {}\" (two 3 3) unit$ (two 1000000 4000000) (two 1 2) (two 3 4)\n";
    let out = harsh_lang::fmt::format(src);
    assert!(out.contains("    println!\n        \"{} {} {} {} {}\"\n        (two 3 3)\n        unit$\n        (two 1000000 4000000)\n"), "{out}");
}

/// A group holding a block-bodied closure keeps its parens when it is called
/// or applied: `(||: ..)$`, `(|x|: ..) 4` (0.9.0 wrote `|| { .. } ()`).
#[test]
fn a_called_block_group_keeps_its_parens() {
    let r = t("fn main$:\n    let n = (||:\n        let a = 2\n        a * 21\n    )$\n    let w = (|x: i32|:\n        x + 1\n    ) 4\n    let z = (do:\n        3\n    ) <- max 2\n    println! \"{} {} {}\" n w z\n").unwrap();
    let f = flat(&r);
    assert!(f.contains("letn=(||{leta=2;a*21})();"), "{r}");
    assert!(f.contains("letw=(|x:i32|{x+1})(4);"), "{r}");
    assert!(f.contains("letz={3}.max(2);"), "{r}");
}

/// A call on a group's value or a call's result juxtaposes its arguments:
/// `(f)(4, 5)` is `(f) 4 5` (it was `(f)( 4, 5 )`, a tuple), `adder(2)(3)` is
/// `(adder 2) 3`.
#[test]
fn a_call_on_a_value_juxtaposes() {
    let h = from("fn adder(n: i32) -> impl Fn(i32) -> i32 {\n    move |x| x + n\n}\nfn main() {\n    let a = adder(2)(3);\n    let v = (|x: i32, y: i32| x + y)(4, 5);\n    let c = (|p: (i32, i32)| p.0)((5, 6));\n}\n");
    assert!(h.contains("let a = (adder 2) 3\n"), "{h}");
    assert!(h.contains("let v = (|x: i32, y: i32| x + y) 4 5\n"), "{h}");
    assert!(flat(&h).contains("p.0)((5,6))"), "{h}");
    let r = t(&h).unwrap();
    let f = flat(&r);
    assert!(f.contains("leta=adder(2)(3);") && f.contains("x+y)(4,5);") && f.contains("p.0)((5,6));"), "{r}");
}

/// A range's bound that is a call is isolated, `0..(half 6)`: written
/// bare, the spacing contradicts precedence (2026-12-02), and the error
/// names the fix.
#[test]
fn a_range_bound_call_is_named_in_the_error() {
    let e = t("fn half (n: u32) -> u32:\n    n / 2\nfn main$:\n    for i in 0..half 6:\n        println! \"{}\" i\n").unwrap_err();
    assert!(e.contains("the spacing contradicts precedence") && e.contains("`0..(half 6)`"), "{e}");
    t("fn half (n: u32) -> u32:\n    n / 2\nfn main$:\n    for i in 0..(half 6):\n        println! \"{}\" i\n").unwrap();
}

/// Parentheses only group (the user's ruling, 2026-12-01): an argument that
/// starts with a group and goes on is one atom and keeps every token. Since
/// 2026-12-02 Rust's precedence carries over and a range is never an atom:
/// a range argument is isolated, and a tight range after a call is refused.
#[test]
fn parentheses_only_group() {
    let cases = [
        ("g ((a)..(b))", "g(a..b)"),
        ("(g (a))..(b)", "g(a)..b"),
        ("g (1..n) 2", "g(1..n,2)"),
        ("g (v)[0]", "g(v[0])"),
        ("g (v)[0] 2", "g(v[0],2)"),
        ("g (add 10)$", "g(add(10)())"),
        ("g (add 10)$ 2", "g(add(10)(),2)"),
        ("take (1..(split n)) 2", "take(1..split(n),2)"),
        ("h ((g a)..b)", "h(g(a)..b)"),
        ("(h (g a))..b", "h(g(a))..b"),
        ("g (f s).0", "g(f(s).0)"),
        ("g (f s).0 2", "g(f(s).0,2)"),
        ("g (f s)[0].1 2", "g(f(s)[0].1,2)"),
        ("show ((f s).0)", "show(f(s).0)"),
        ("half (6..x)", "half(6..x)"),
        ("(half 6)..x", "half(6)..x"),
        ("x .. half 6", "x..half(6)"),
        ("g (a) (b)", "g(a,b)"),
        ("g (a, b)", "g((a,b))"),
        ("f (n * 2) (-1) (&x)", "f(n*2,-1,&x)"),
        ("f (n * 2) -1 &x &mut y", "f(n*2,-1,&x,&muty)"),
    ];
    for (h, want) in cases {
        let r = t(&format!("fn main$:\n    let r = {h}\n")).unwrap();
        assert!(flat(&r).contains(&format!("letr={want};")), "{h}\n{r}");
    }
    for refused in ["g (a)..(b)", "half 6..x", "take 0..3", "h (g a)..b", "g (1)..n"] {
        let e = t(&format!("fn main$:\n    let r = {refused}\n")).unwrap_err();
        assert!(e.contains("the spacing contradicts precedence"), "{refused}\n{e}");
    }
}

/// A range's bound that is a call is isolated, whatever the start -- a
/// name, a literal, a group, none -- in an index too; one rule, one message
/// (2026-12-02: the spacing contradicts precedence). Spaced, the range is
/// read by precedence: `x .. half 6` is `x..half(6)`.
#[test]
fn a_range_bound_call_is_refused_everywhere() {
    for (h, shown) in [
        ("x..half 6", "x..(half 6)"),
        ("0..half 6", "0..(half 6)"),
        ("x..(split n) 2", "x..((split n) 2)"),
        ("..h a", "..(h a)"),
        ("x..=h a", "x..=(h a)"),
        ("v[x..h a]", "x..(h a)"),
    ] {
        let e = t(&format!("fn main$:\n    let r = {h}\n")).unwrap_err();
        assert!(e.contains("the spacing contradicts precedence") && e.contains(&format!("`{shown}`")), "{h}\n{e}");
    }
}

/// The round trip keeps no unnecessary parens either way (the user's
/// ruling, 2026-12-01): `hrs-from` writes the minimal Harsh, and `hrs`
/// gives the Rust back token for token -- a range bound holding an
/// operator keeps its parens in the Rust (2026-12-02).
#[test]
fn the_round_trip_writes_minimal_parens() {
    let rust = "fn main() {\n    let r1 = h(a..b);\n    let r2 = h(g(a)..b);\n    let r3 = h(g(a))..b;\n    let r4 = x..h(a);\n    let r5 = take(1..split(n), 2);\n    let r6 = g(v[0]);\n    let r7 = g(add(10)());\n    let r8 = g(f(s).0);\n    let r9 = g(f(s)[0], 2);\n    let r10 = x..split(n)(2);\n    let r11 = g(-1, &x, n * 2, s.len());\n    let r12 = g((n + 1)..m);\n}\n";
    let h = from(rust);
    for want in [
        "let r1 = h (a..b)\n", "let r2 = h ((g a)..b)\n", "let r3 = (h (g a))..b\n", "let r4 = x..(h a)\n",
        "let r5 = take (1..(split n)) 2\n", "let r6 = g v[0]\n", "let r7 = g (add 10)$\n", "let r8 = g (f s).0\n",
        "let r9 = g (f s)[0] 2\n", "let r10 = x..((split n) 2)\n", "let r11 = g -1 &x (n * 2) (s <- len$)\n",
        "let r12 = g ((n + 1)..m)\n",
    ] {
        assert!(h.contains(want), "{want}\n{h}");
    }
    let back = t(&h).unwrap();
    assert_eq!(flat(&back).replace(";}", "}"), flat(rust).replace(";}", "}"), "{back}");
}

/// Found building 0.11.0: an open range is an atom only where the
/// arguments end, so `hrs-from` keeps `view (1..) (1..)`; a control block's
/// empty body is `()` (it was `if a { } else if b:`, its `else` stranded);
/// a literal that is a chain's receiver goes on one line (it was `count =
/// 0)    <- skip 1)`); a negative stays tight, `g (-1)`.
#[test]
fn converter_findings_of_0_11_0() {
    let h = from("fn main() {\n    let w = a.view(1.., 1..);\n    if a {\n    } else if b {\n        f();\n    }\n    let s = Counter {\n        count: 0,\n    }.count + 1;\n    let n = g(-1);\n}\n");
    assert!(h.contains("a <- view (1..) (1..)"), "{h}");
    assert!(h.contains("    if a:\n        ()\n    else if b:\n"), "{h}");
    assert!(h.contains("let s = (Counter\\ count = 0) <- count + 1\n"), "{h}");
    assert!(h.contains("let n = g -1\n"), "{h}");
    t(&h).unwrap();
}

/// A closure's typed parameters are no old literal (found 2026-12-04): the
/// check for the retired `P: field = value` read `a: u32 .. msg = m` as one
/// and refused `|m: String, a: u32| E\ msg = m, span = a`, naming `a`. Typed
/// or not, the closure is the same; the old form is still refused, and
/// `hrs-from`'s output builds.
#[test]
fn a_closures_typed_parameters_are_no_old_literal() {
    let pre = "struct E\n    msg: String\n    span: u32\n\nfn main$:\n";
    for body in [
        "let err = |m: String, a: u32| E\\ msg = m, span = a",
        "let err = move |msg: &str, at: u32| E\\ msg = msg <- to_string$, span = at",
        "let err = |m, a| E\\ msg = m, span = a",
    ] {
        let r = t(&format!("{pre}    {body}\n    ()\n"));
        assert!(r.is_ok(), "{body}: {r:?}");
    }
    let e = t(&format!("{pre}    let e = E: msg = String.new$, span = 1\n    ()\n")).unwrap_err();
    assert!(e.contains("a struct is built with `E\\`"), "{e}");
    let h = from("struct E { msg: String, span: u32 }\nfn main() {\n    let err = |msg: &str, at: u32| E { msg: msg.to_string(), span: at };\n}\n");
    assert!(t(&h).is_ok(), "{h}");
}
