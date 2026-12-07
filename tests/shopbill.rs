// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What building ShopBill found (HARSH-ISSUES.md, S1-S7), and the rulings of
//! 2026-10-05 and 2026-10-12 that came from it: one test each, so they stay
//! fixed.

fn t(src: &str) -> Result<String, String> {
    harsh_lang::driver::transpile_str(src).map_err(|e| e.to_string())
}

fn flat(s: &str) -> String {
    s.split_whitespace().collect()
}

/// S1: a literal inside a tuple argument, isolated, keeps every `)`.
#[test]
fn s1_a_literal_in_a_tuple_argument() {
    let r = t("struct P\n    x: i32\nfn main$:\n    let mut v: Vec<(i32, P)> = Vec.new$\n    v <- push (1, (P\\ x = 1))\n").unwrap();
    assert!(flat(&r).contains("v.push((1,P{x:1,}))"), "{r}");
}

/// S2: a multi-line literal as an argument, isolated.
#[test]
fn s2_a_multi_line_literal_argument() {
    let r = t("struct C\n    id: u32\nfn main$:\n    let mut v: Vec<C> = Vec.new$\n    v <- push (C\\\n        id = 1\n    )\n").unwrap();
    assert!(flat(&r).contains("v.push(C{id:1,})"), "{r}");
}

/// S4: a chain broken inside a moved `let x = match` block formats, and
/// formats once.
#[test]
fn s4_a_chain_in_a_moved_block_formats() {
    let src = "async fn f (slug: &str) -> Result<(), String>:\n    let x = match labor_op\\\n        Some op => do:\n            let row: Option<(String, String)> =\n                sqlx.query_as \"SELECT 1\"\n                    <- bind (op <- clone$) <- fetch_optional (&mut *tx) <- await <- map_err text ?\n            (Some op, 1)\n        None => do:\n            (None, 2)\n    tx <- commit$ <- await <- map_err text ?\n    Ok ()\n";
    let (out, backed_out) = harsh_lang::fmt::format_checked(src);
    assert!(!backed_out);
    assert!(out.contains("                        <- fetch_optional (&mut *tx)\n"), "{out}");
    assert_eq!(harsh_lang::fmt::format(&out), out);
}

/// S5 and the constructor rule: after a constructor the files declare (or
/// `Some`, `Ok`, `Err`), a single argument needs no parentheses; after any
/// other name `&` is bit-and.
#[test]
fn s5_constructors_take_a_single_argument() {
    let r = t("fn row$ -> Option<String>: None\nfn main$:\n    let x = 1\n    let Some mut line = row$ else:\n        return\n    let a = Some &x\n    let n = 2\n    let b = n & x\n    ()\n").unwrap();
    assert!(r.contains("let Some(mut line) = row()") && r.contains("Some(&x)") && r.contains("n & x"), "{r}");
    // A constructor is one the files declare (or the prelude's), never a
    // matter of case: a function in UpperCamelCase keeps bit-and, and a
    // declared tuple struct applies.
    let r = t("struct Wrap<'a> (&'a i32)\n#[allow non_snake_case]\nfn MyFunction x: i32 -> i32: x\nfn main$:\n    let x = 1\n    let w = Wrap &x\n    let b = MyFunction & x\n    ()\n").unwrap();
    assert!(r.contains("Wrap(&x)") && r.contains("MyFunction & x"), "{r}");
}

/// S6: a record literal inside a juxtaposed `vec!` argument.
#[test]
fn s6_a_record_literal_in_vec() {
    // The literal is isolated inside its tuple (0.11.0, the user's ruling of
    // 2026-11-30): ShopBill's own `("b", R.B\ s = ..)` is refused now, and
    // `hrs fmt` isolates it.
    let r = t("enum R\n    A\n    B\n        s: String\nfn main$:\n    let v = vec!\n        ((\"a\", R.A))\n        ((\"b\", (R.B\\ s = String.from \"x\")))\n    ()\n").unwrap();
    assert!(flat(&r).contains("R::B{s:String::from(\"x\")}"), "{r}");
}

/// A range argument is isolated (2026-12-02, replacing 2026-10-05's "ranges
/// of atoms are atoms"): by Rust's precedence `f 0..3` is `f(0)..3`, and its
/// spacing says otherwise, so it is refused.
#[test]
fn a_range_argument_is_isolated() {
    let r = t("fn f r: std.ops.Range<i32> -> i32: 1\nfn main$:\n    let n = 5\n    let a = f (0..3)\n    let b = f ((n + 1)..9)\n    ()\n").unwrap();
    assert!(r.contains("f(0..3)") && r.contains("f((n + 1)..9)"), "{r}");
    assert!(t("fn f r: std.ops.Range<i32> -> i32: 1\nfn main$:\n    let a = f 0..3\n").is_err());
}

/// Rule 1 for holes: a hole's code is Harsh, so a mark in its strings is text.
#[test]
fn a_mark_in_a_holes_string_is_text() {
    let r = t("use dioxus.prelude.*\n\nfn App$ -> Element:\n    rsx! {\n        p { {@: format! \"a:@b\" :@} }\n    }\n").unwrap();
    assert!(r.contains("format!(\"a:@b\")"), "{r}");
}

/// A bare lone parameter before `do:` keeps its `)`.
#[test]
fn a_bare_parameter_before_do() {
    let r = t("fn process & mut x: &mut i32 do:\n    ()\n").unwrap();
    assert!(r.contains("fn process(& mut x: &mut i32) {"), "{r}");
}

/// A tuple index applies to one atom: a call whose result is indexed is
/// isolated in Harsh, `(f src).0`, and written `f(src).0` in Rust -- both ways.
#[test]
fn a_tuple_index_on_a_calls_result() {
    let r = t("fn f s: &str -> (String, bool):\n    (s <- to_string$, true)\nfn main$:\n    let a = (f \"x\").0\n    ()\n").unwrap();
    assert!(r.contains("let a = f(\"x\").0;"), "{r}");
    let h = harsh_lang::driver::convert_str("fn f(s: &str) -> (String, bool) { (s.to_string(), true) }\nfn main() { let a = f(\"x\").0; }\n").unwrap();
    assert!(h.contains("(f \"x\").0"), "{h}");
}

/// `thread_local! { … }` converts: the hole covers the expression only (Rust's
/// parser reads `Cell<bool> = …` as no expression, 2026-10-06), the `}`
/// ends its line, and the next item starts a statement, not a continuation.
#[test]
fn thread_local_converts_and_returns() {
    let rust = "use std::cell::Cell;\n\nthread_local! {\n    /// A flag.\n    static FLAG: Cell<bool> = Cell::new(false);\n}\n\n/// Reads it.\npub fn read() -> bool {\n    FLAG.with(|f| f.get())\n}\n";
    let h = harsh_lang::driver::convert_str(rust).unwrap();
    assert!(h.contains("static FLAG: Cell<bool> = @: Cell.new false :@;"), "{h}");
    assert!(h.contains("}\n/// Reads it.\npub fn read$ -> bool:"), "{h}");
    assert!(t(&h).is_ok(), "{h}");
}

/// A statement after an attribute converts like any other: its calls are
/// juxtaposed, not left as a comma list (one tuple argument in Harsh).
#[test]
fn a_statement_after_an_attribute_converts() {
    let h = harsh_lang::driver::convert_str("fn g(a: i32, b: i32) -> i32 { a }\nfn f(a: i32, b: i32) {\n    #[allow(unused)]\n    let y = g(a, b);\n}\n").unwrap();
    assert!(h.contains("let y = g a b"), "{h}");
}

/// An indexed group as an argument: parentheses only group (the user's
/// ruling, 2026-12-01), so `(pair s).0` is one atom and `show (pair s).0` is
/// `show(pair(s).0)` -- the 2026-10-06 refusal guarded a bug that took the
/// argument's first `(` for a group. The isolated form stays valid.
#[test]
fn an_indexed_group_argument_is_one_atom() {
    let pre = "fn pair s: &str -> (String, usize): (s <- to_uppercase$, s <- len$)\nfn show s: String -> String: s\nfn main$:\n";
    let r = t(&format!("{pre}    let a = show (pair \"x\").0\n")).unwrap();
    assert!(r.contains("show(pair(\"x\").0)"), "{r}");
    let r = t(&format!("{pre}    let a = show ((pair \"x\").0)\n    println! \"{{}}\" ((pair \"x\").0)\n")).unwrap();
    assert!(r.contains("show(pair(\"x\").0)") && r.contains("println!(\"{}\", pair(\"x\").0)"), "{r}");
}

/// The layout of `&` (2026-10-06; since 2026-12-02 its spacing carries
/// meaning): a reference is tight, `&arg`, and a tight `&` with a space
/// before it starts an argument, `myfunc &arg`; bit-and is spaced, `a & b`.
/// `hrs-from` writes it; `hrs fmt` only tightens a reference. An operator
/// spaced on one side, `a& b`, is refused since 2026-12-03, and `hrs fmt`
/// leaves a file it cannot transpile as written.
#[test]
fn the_layout_of_ampersand() {
    let rust = "fn myfunc(x: &i32) -> i32 { *x }\nfn bump(x: &mut i32) { *x += 1; }\nfn main() {\n    let mut arg = 1;\n    let operand = 2;\n    let a = myfunc(& arg);\n    bump(& mut arg);\n    let c = Some(&arg);\n    let d = operand&operand;\n}\n";
    let h = harsh_lang::driver::convert_str(rust).unwrap();
    for want in ["let a = myfunc &arg", "bump &mut arg", "let c = Some &arg", "let d = operand & operand"] {
        assert!(h.contains(want), "{want} in:\n{h}");
    }
    let messy = "fn myfunc x: &i32 -> i32: *x\nfn main$:\n    let mut arg = 1\n    let operand = 2\n    let a = myfunc (& arg)\n    let c = Some & arg\n    let d = operand & operand\n    let e = myfunc &arg\n";
    let f = harsh_lang::fmt::format(messy);
    for want in ["myfunc (&arg)", "Some &arg", "operand & operand", "let e = myfunc &arg"] {
        assert!(f.contains(want), "{want} in:\n{f}");
    }
    let (a, b) = (t(messy).unwrap(), t(&f).unwrap());
    assert_eq!(flat(&a), flat(&b), "the spacing changed the Rust");
    assert!(t("fn main$:\n    let d = 1&2\n").unwrap().contains("let d = 1&2;"));
    let e = t("fn main$:\n    let d = 1& 2\n").unwrap_err();
    assert!(e.contains("tight on both sides or spaced on both"), "{e}");
}

/// `hrs fmt` formats and never adds or removes a token (the user's ruling,
/// 2026-12-02): `Some (&x)` keeps its parentheses (it wrote `Some &x`
/// until 0.11.0), and so does every pair the author wrote.
#[test]
fn fmt_never_adds_or_removes_a_token() {
    let src = "struct P\n    v: i32\n\nimpl P\n    fn x (&self) -> &i32:\n        &self <- v\n\nfn main$:\n    let x = 1\n    let a = Some (&x)\n    assert_eq! (Some (&1)) (Some (&1))\n    let f = Some (&x) (&x)\n    let g = 2 + (x) - 1\n    ()\n";
    assert_eq!(harsh_lang::fmt::format(src), src);
}

/// S2, ruled 2026-10-12 (0.8.2): a literal as an argument is isolated, and
/// the bare form is refused with the isolated one named -- it became
/// `push(Card) { .. }`, rustc pointing at the generated brace. A constructor's
/// single argument is no exception: `Ok (View\ ..)`.
#[test]
fn s2_a_bare_literal_argument_is_refused() {
    let decl = "struct Card\n    id: u32\n\nstruct P<T>\n    x: T\n\n";
    for (body, want) in [
        ("fn main$:\n    let mut v = Vec.new$\n    v <- push Card\\\n        id = 1\n", "`push (Card\\ …)`"),
        ("fn f$ -> Result<Card, String>:\n    Ok Card\\\n        id = 1\n", "`Ok (Card\\ …)`"),
        ("fn f$ -> Option<Card>: Some Card\\ id = 1\n", "`Some (Card\\ …)`"),
        ("fn main$:\n    let v = vec! Card\\ id = 1\n", "`vec! (Card\\ …)`"),
        ("fn main$:\n    let mut v = Vec.new$\n    v <- push P.<i32>\\ x = 1\n", "`push (P.<i32>\\ …)`"),
    ] {
        let e = t(&format!("{decl}{body}")).unwrap_err();
        assert!(e.contains("a literal as an argument is isolated") && e.contains(want), "{want}\n{e}");
    }
    // The isolated forms, and a literal that is no argument, are accepted.
    let r = t(&format!("{decl}fn f$ -> Option<Card>:\n    let a = Card\\ id = 1\n    let mut v = Vec.new$\n    v <- push (Card\\\n        id = 2\n    )\n    v <- push (P.<i32>\\ x = 3)\n    let w = vec! (Card\\ id = 4) (Card\\ id = 5)\n    return Some (Card\\ id = 6)\n")).unwrap();
    assert!(flat(&r).contains("v.push(Card{id:2,})") && flat(&r).contains("returnSome(Card{id:6,})"), "{r}");
}

/// S7: the project's folders are mirrored into `export/` -- real
/// folders, each file a hard link -- not linked: Dioxus's `asset!` resolves a
/// symbolic link back to the project, outside `CARGO_MANIFEST_DIR`, and
/// refuses the file. The mirror follows the project at every pass 1.
#[cfg(unix)]
#[test]
fn s7_the_projects_folders_are_mirrored_not_linked() {
    use std::os::unix::fs::MetadataExt;
    use std::process::Command;
    let d = std::env::temp_dir().join(format!("harsh-shopbill-s7-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let hrs = env!("CARGO_BIN_EXE_hrs");
    assert!(Command::new(hrs).args(["new", "app"]).current_dir(&d).output().unwrap().status.success());
    let app = d.join("app");
    std::fs::create_dir_all(app.join("assets/img")).unwrap();
    std::fs::write(app.join("assets/main.css"), "body{}").unwrap();
    std::fs::write(app.join("assets/img/a.png"), "x").unwrap();
    std::fs::write(app.join("Hrs.toml"), "[dependencies]\n").unwrap();
    let pass1 = || assert!(Command::new(hrs).args(["-c", "version"]).current_dir(&app).output().unwrap().status.success());
    // A symbolic link left by an earlier `hrs` is replaced.
    std::fs::create_dir_all(app.join("export")).unwrap();
    std::os::unix::fs::symlink(app.join("assets"), app.join("export/assets")).unwrap();
    pass1();
    let m = app.join("export/assets");
    assert!(!std::fs::symlink_metadata(&m).unwrap().file_type().is_symlink() && m.is_dir());
    let ino = |p: &std::path::Path| std::fs::metadata(p).unwrap().ino();
    assert_eq!(ino(&app.join("assets/main.css")), ino(&m.join("main.css")));
    // Replaced by an editor, added, removed: followed at the next pass.
    std::fs::write(app.join("assets/main.css.new"), "body{color:red}").unwrap();
    std::fs::rename(app.join("assets/main.css.new"), app.join("assets/main.css")).unwrap();
    std::fs::write(app.join("assets/b.js"), "y").unwrap();
    std::fs::remove_file(app.join("assets/img/a.png")).unwrap();
    pass1();
    assert_eq!(std::fs::read_to_string(m.join("main.css")).unwrap(), "body{color:red}");
    assert_eq!(ino(&app.join("assets/main.css")), ino(&m.join("main.css")));
    assert!(m.join("b.js").is_file() && !m.join("img/a.png").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// S2's layout, ruled 2026-10-13: a multi-line literal argument has its
/// fields one unit past the literal's name; its `)` ends the last field
/// (2026-11-30: parens belong to the argument they isolate). When
/// the fields would pass the width, the `(` goes beneath the callee, one
/// unit past it; and when even that is too far, a long link goes to its own
/// line first. One run is enough, and the Rust is the same.
#[test]
fn s2_a_literal_argument_is_laid_out_past_its_name() {
    let head = "struct Card\n    id: u32\n    title: String\n\nfn main$:\n";
    let cases = [
        (
            "    cards <- push (Card\\\n        id = 2\n        title = String.from \"Review\"\n    )\n",
            "    cards <- push (Card\\\n                       id = 2\n                       title = String.from \"Review\")\n",
        ),
        (
            "    cards <- very_long_method_called_push (Card\\\n        id = 2\n        title = String.from \"Review\"\n    )\n",
            "    cards <- very_long_method_called_push\n                 (Card\\\n                      id = 2\n                      title = String.from \"Review\")\n",
        ),
        (
            "    very_extremely_long_struct_called_cards <- very_extremely_long_method_called_push (Card\\\n        id = 2\n        title = String.from \"Review\"\n    )\n",
            "    very_extremely_long_struct_called_cards\n        <- very_extremely_long_method_called_push\n               (Card\\\n                    id = 2\n                    title = String.from \"Review\")\n",
        ),
        // Beside a short receiver the link stays, even when the fields
        // still pass the width: a line of its own would gain two columns.
        (
            "    cards <- extend_from_a_rather_long_method_name (Card\\\n        id = 2\n        title = String.from \"Review, with a title long enough\"\n    )\n",
            "    cards <- extend_from_a_rather_long_method_name\n                 (Card\\\n                      id = 2\n                      title = String.from \"Review, with a title long enough\")\n",
        ),
    ];
    for (src, want) in cases {
        let src = format!("{head}{src}");
        let got = harsh_lang::fmt::format(&src);
        assert_eq!(got, format!("{head}{want}"), "\n{got}");
        assert_eq!(harsh_lang::fmt::format(&got), got, "a second run changed it");
        assert_eq!(flat(&t(&got).unwrap()), flat(&t(&src).unwrap()));
    }
}
