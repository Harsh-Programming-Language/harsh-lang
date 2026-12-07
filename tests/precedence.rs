//! The user's rulings of 2026-12-02 (0.12.0): Rust's precedence carries
//! over, and a line whose spacing contradicts it is refused; a tight prefix
//! after a space starts an argument; `<-` is tight or spaced on both sides;
//! `hrs fmt` never adds or removes a token; `hrs-from` writes the minimal
//! Harsh.

fn t(src: &str) -> Result<String, String> {
    harsh_lang::driver::transpile_str(src).map_err(|e| e.to_string())
}

fn flat(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn line(body: &str) -> Result<String, String> {
    let body = if body.ends_with(':') { format!("{body}\n        ()") } else { body.to_string() };
    t(&format!("fn main$:\n    {body}\n    ()\n"))
}

#[test]
fn the_consequences_table() {
    for (h, rust) in [
        ("let n = 2 + fun x - 1", "letn=2+fun(x)-1;"),
        ("let n = fun &x + 1", "letn=fun(&x)+1;"),
        ("let n = fun &x <- len$", "letn=fun(&x).len();"),
        ("let n = !contains xs 3", "letn=!contains(xs,3);"),
        ("let n = -fun x", "letn=-fun(x);"),
        ("for i in 0..n-1:", "foriin0..n-1{"),
        ("for i in 0..(n - 1):", "foriin0..(n-1){"),
        ("let r = (a + 1)..(b * 2)", "letr=(a+1)..(b*2);"),
        ("let n = take (0..3)", "letn=take(0..3);"),
        ("let n = (half 6)..x", "letn=half(6)..x;"),
        ("let n = x..(half 6)", "letn=x..half(6);"),
        ("let n = x .. half 6", "letn=x..half(6);"),
        ("let r = &self <- items", "letr=&self.items;"),
        ("let r = *counter <- lock$", "letr=*counter.lock();"),
        ("let r = -x <- abs$", "letr=-x.abs();"),
    ] {
        let r = line(h).unwrap_or_else(|e| panic!("{h}: {e}"));
        assert!(flat(&r).contains(rust), "{h}\n{r}");
    }
    for h in [
        "let n = fun x+1",
        "let n = 2+fun x",
        "let n = fun &x<-len$",
        "for i in 0..n - 1:",
        "let r = a + 1..b * 2",
        "let n = take 0..3",
        "let n = half 6..x",
        "let n = x..half 6",
        "let n = g (a)..(b)",
        "let n = a+b * c",
        "let s = v[..n - 1]",
    ] {
        let e = line(h).unwrap_err();
        assert!(e.contains("the spacing contradicts precedence"), "{h}: {e}");
    }
}

#[test]
fn a_tight_prefix_starts_an_argument() {
    for (h, rust) in [
        ("let n = fun &x &b c &d", "letn=fun(&x,&b,c,&d);"),
        ("let n = fun (& x) (& b) c &d", "letn=fun(&x,&b,c,&d);"),
        ("let n = fun &v[0]", "letn=fun(&v[0]);"),
        ("let n = fun &t.0", "letn=fun(&t.0);"),
        ("let n = fun &(a + b)", "letn=fun(&(a+b));"),
        ("let n = f -1", "letn=f(-1);"),
        ("let n = f *c", "letn=f(*c);"),
        ("let n = f !ok", "letn=f(!ok);"),
        ("let n = f &mut x", "letn=f(&mutx);"),
        ("let n = f &&x", "letn=f(&&x);"),
        ("let n = guess <- cmp &secret", "letn=guess.cmp(&secret);"),
        ("let d = a -b", "letd=a(-b);"),
        ("let d = a - b", "letd=a-b;"),
        ("let d = a-b", "letd=a-b;"),
        ("let m = flags & mask", "letm=flags&mask;"),
        ("let m = flags &mask", "letm=flags(&mask);"),
        ("let n = x < -1", "letn=x<-1;"),
        ("let n = x - -1", "letn=x--1;"),
        ("let v = vec! 1 -2 3", "letv=vec!(1,-2,3);"),
        // After a macro's `!` too, a literal behind the prefix included
        // (found 2026-12-06: `vec! -3.0 4.0`, which 0.14's `hrs-from`
        // writes, was "a literal cannot be applied").
        ("let v = vec! -3.0 4.0", "letv=vec!(-3.0,4.0);"),
        ("let v = m! -3 y", "letv=m!(-3,y);"),
        ("let v = m! &3 4", "letv=m!(&3,4);"),
        ("let v = m! -x 4", "letv=m!(-x,4);"),
    ] {
        let r = line(h).unwrap_or_else(|e| panic!("{h}: {e}"));
        assert!(flat(&r).contains(rust), "{h}\n{r}");
    }
    // Tight on both sides, `&` is bit-and, as `a-b` is a subtraction
    // (2026-12-03); its operands are tight too, or the line is refused.
    assert!(flat(&line("let m = flags&mask").unwrap()).contains("letm=flags&mask;"));
    assert!(line("let m = f flags&mask").unwrap_err().contains("the spacing contradicts precedence"));
}

#[test]
fn fmt_keeps_the_spacing_and_every_token() {
    let src = "fn foo (v: &Vec<i32>) -> usize:\n    v <- len$\n\nfn main$:\n    let n = 5\n    let v = vec! 1 2 3\n    for i in 0..n-1:\n        println! \"{i}\"\n    let c = v<-len$\n    let d = foo &v\n    let e = ((n))\n    let f = foo (&v)\n    let g = 2 + (n) - 1\n    ()\n";
    assert_eq!(harsh_lang::fmt::format(src), src);
}

#[test]
fn hrs_from_writes_the_minimal_harsh() {
    let rust = "fn main() {\n    let v = vec![1, 2, 3];\n    let n = v.len();\n    for i in 0..n - 1 {\n        let _ = i;\n    }\n    let a = take(0..3);\n    let b = half(6)..x;\n    let c = x..half(6);\n    let d = fun(&v) + 1;\n    let f = v.len()-1;\n    let g = neg(-1);\n    let h = &v[1..n - 1];\n    let m = x + 1..n * 2;\n    let i = 5-1;\n    std::io::stdin().read_line(&mut s).ok();\n}\n";
    let h = harsh_lang::driver::convert_str(rust).unwrap();
    for want in [
        "for i in 0..(n - 1):", "let a = take (0..3)", "let b = (half 6)..x", "let c = x..(half 6)",
        "let d = fun &v + 1", "let f = v <- len$ - 1", "let g = neg -1", "let h = &v[1..(n - 1)]",
        "let m = (x + 1)..(n * 2)", "let i = 5 - 1", "std.io.stdin$ <- read_line &mut s <- ok$",
    ] {
        assert!(h.contains(want), "{want}\n{h}");
    }
    t(&h).unwrap();
    // A negative first in a macro's arguments reads back (2026-12-06).
    let h = harsh_lang::driver::convert_str("fn main() {\n    let m = vec!(vec!(1.0, - 2.0), vec!(- 3.0, 4.0));\n}\n").unwrap();
    assert!(h.contains("vec! (vec! 1.0 -2.0) (vec! -3.0 4.0)"), "{h}");
    assert!(flat(&t(&h).unwrap()).contains("letm=vec!(vec!(1.0,-2.0),vec!(-3.0,4.0));"), "{h}");
}

/// A1 (the user, 2026-12-03): a tight `<` or `>` is judged like every other
/// operator. The angles of a generic list are not: after a `.`, in a type,
/// in a header, in a qualified path.
#[test]
fn a_tight_comparison_beside_a_call_is_refused() {
    for bad in ["let n = f a<b", "let n = f a>b"] {
        let e = line(bad).unwrap_err();
        assert!(e.contains("the spacing contradicts precedence"), "{bad}: {e}");
    }
    for (h, rust) in [
        ("let n = (f a)<b", "letn=f(a)<b;"),
        ("let n = f (a<b)", "letn=f(a<b);"),
        ("let n = f a < b", "letn=f(a)<b;"),
        ("let n = a<b", "letn=a<b;"),
        ("let v: Vec<Vec<u8>> = x <- parse.<Vec<u8>>$", "letv:Vec<Vec<u8>>=x.parse::<Vec<u8>>();"),
        ("let m = x <- collect.<HashMap<u8, Vec<u8>>>$", "letm=x.collect::<HashMap<u8,Vec<u8>>>();"),
    ] {
        assert_eq!(flat(&line(h).unwrap()), format!("fnmain(){{{rust}}}"), "{h}");
    }
}

/// A2 (the user, 2026-12-03): an operator is tight on both sides or spaced
/// on both, as `<-` is. A space on the left only starts an argument.
#[test]
fn an_operator_spaced_on_one_side_is_refused() {
    for bad in ["let n = f x+ 1", "let n = x+ 1", "let n = flags& mask", "let n = a ||- b", "let n = x< -1", "let n = x* 2"] {
        let e = line(bad).unwrap_err();
        assert!(e.contains("tight on both sides or spaced on both"), "{bad}: {e}");
    }
    assert_eq!(flat(&line("let n = a -b").unwrap()), "fnmain(){letn=a(-b);}");
    assert_eq!(flat(&line("let n = x * -1").unwrap()), "fnmain(){letn=x*-1;}");
    // `hrs-from` spaces what a macro's tokens left one-sided, `y> x`.
    let h = harsh_lang::driver::convert_str("fn main() {\n    let y = 2;\n    let x = 1;\n    let b = (true &&(y> x));\n}\n").unwrap();
    assert!(h.contains("y > x"), "{h}");
}

/// A unary minus stands against what it negates (the user, 2026-12-06,
/// superseding "`(- 1)` is `-1`" of 2026-12-03): the space carries no
/// meaning and reads as a binary minus missing its left side, beside `<-`
/// and the reserved `<<-`. A minus after an operand is binary, spaced or
/// tight; a section's minus is binary too. `!` and `*` are not judged.
#[test]
fn a_unary_minus_stands_against_what_it_negates() {
    for refused in ["let n = x + - y", "let n = x - - y", "let n = x == - y", "let n = - y", "let n = f (- 1)", "let n = x << - 1", "let n = 0.. - 1", "return - x"] {
        let e = line(refused).expect_err(refused);
        assert!(e.contains("a unary minus stands against what it negates"), "{refused}: {e}");
    }
    let pattern = t("fn main$:\n    let z = match 3\\\n        - 3 => 1\n        _ => 0\n    ()\n").expect_err("a pattern");
    assert!(pattern.contains("`-3`"), "{pattern}");
    for (ok, rust) in [
        ("let n = x + -y", "letn=x+-y;"),
        ("let n = x - -y", "letn=x--y;"),
        ("let n = x - y", "letn=x-y;"),
        ("let n = x-y", "letn=x-y;"),
        ("let n = f -1", "letn=f(-1);"),
        ("let n = f (-1)", "letn=f(-1);"),
        ("let n = x << -1", "letn=x<<-1;"),
        ("let n = |v: i32| -v", "letn=|v:i32|-v;"),
        ("let n = x + ! ok", "letn=x+!ok;"),
        ("let n = x * * p", "letn=x**p;"),
    ] {
        let r = line(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        assert!(flat(&r).contains(rust), "{ok}\n{r}");
    }
    // Sections: the minus is binary, its left operand written in.
    let r = line("let n: Vec<i32> = v <- iter$ <- map ||- 1|| <- collect$").unwrap();
    assert!(flat(&r).contains("|x|x-1"), "{r}");
    let r = line("let n: Vec<i32> = v <- iter$ <- map ||10 -|| <- collect$").unwrap();
    assert!(flat(&r).contains("|x|10-x"), "{r}");
    // `hrs-from` writes it tight, and the round trip compiles.
    let rust = "fn main() {\n    let x: i32 = 7;\n    let y: i32 = 2;\n    let z = x + - y;\n    let w = x - - y;\n    let v = - y;\n    let c = |q: i32| - q;\n    println!(\"{} {} {} {}\", z, w, v, c(3));\n}\n";
    let h = harsh_lang::driver::convert_str(rust).unwrap();
    for want in ["let z = x + -y", "let w = x - -y", "let v = -y", "|q: i32| -q"] {
        assert!(h.contains(want), "{want}\n{h}");
    }
    t(&h).unwrap();
}

/// `<<-` is reserved, for a binding form a later Harsh may have (the user,
/// 2026-12-06): until 0.14 `x <<- 1` was `x << -1`, and its meaning must
/// not change after 1.0. Every spacing of the three characters is refused,
/// naming the shift as it is written.
#[test]
fn shift_left_minus_is_reserved() {
    for refused in ["let n = x <<- 1", "let n = x<<-1", "let n = x <<-1", "let n = x<<- 1"] {
        let e = line(refused).expect_err(refused);
        assert!(e.contains("`<<-` is reserved") && e.contains("<< -"), "{refused}: {e}");
    }
    assert!(flat(&line("let n = x << -1").unwrap()).contains("letn=x<<-1;"));
    assert!(flat(&line("let n = x >> -1").unwrap()).contains("letn=x>>-1;"));
    assert!(harsh_lang::driver::convert_str("fn main() { let x = 1i64 << 3; let y = x<<-1; }").unwrap().contains("x << -1"));
}

/// Operator sections (the user, 2026-12-03): `||+ 1||` is `|x| x + 1`,
/// `||10 -||` is `|x| 10 - x`. `|| -1` stays a closure that takes nothing.
#[test]
fn operator_sections() {
    for (h, rust) in [
        ("let v = xs <- map ||+ 1||", "letv=xs.map(|x|x+1);"),
        ("let v = xs <- map ||- 1||", "letv=xs.map(|x|x-1);"),
        ("let v = xs <- map ||10 -||", "letv=xs.map(|x|10-x);"),
        ("let v = xs <- filter ||> 0||", "letv=xs.filter(|x|x>0);"),
        ("let v = xs <- map ||* x||", "letv=xs.map(|y|y*x);"),
        ("let v = xs <- map ||+ f a||", "letv=xs.map(|x|x+f(a));"),
        ("let v = f ||+ 1|| 3", "letv=f(|x|x+1,3);"),
        ("let v = || -1", "letv=||-1;"),
        ("let v = a || b", "letv=a||b;"),
    ] {
        assert_eq!(flat(&line(h).unwrap()), format!("fnmain(){{{rust}}}"), "{h}");
    }
    let e = line("let v = xs <- map ||+f a||").unwrap_err();
    assert!(e.contains("the spacing contradicts precedence"), "{e}");
    // `hrs fmt` keeps a section as written.
    let src = "fn main$:\n    let v = vec! 1 2 3\n    let w: Vec<i32> = v <- iter$ <- map ||* 2|| <- collect$\n    let n: Vec<i32> = w <- iter$ <- map ||10 -|| <- collect$\n    ()\n";
    assert_eq!(harsh_lang::fmt::format(src), src);
}

/// Function composition (the user, 2026-12-04): `f <<| g` -- or `f • g`
/// (U+2022), `f ∘ g` (U+2218) -- is f after g, `move |x| f(g(x))`; `g |>> f`
/// is the same function in the pipes' order. The pipes cannot compose: `f |> g` passes
/// `f` to `g`. The degree sign is refused, naming `∘`. A macro's brace body
/// is its DSL's: `<<|` there is left as written.
#[test]
fn function_composition() {
    let pre = "fn f x: i32 -> i32: x + 1\nfn g x: i32 -> i32: x * 10\nfn add (a: i32) (b: i32) -> i32: a + b\nfn main$:\n";
    let run = |body: &str| t(&format!("{pre}    {body}\n    ()\n"));
    for (h, rust) in [
        ("let h = f <<| g", "leth=move|x|f(g(x));"),
        ("let h = g |>> f", "leth=move|x|f(g(x));"),
        ("let h = f ∘ g", "leth=move|x|f(g(x));"),
        ("let h = f • g", "leth=move|x|f(g(x));"),
        ("let p = grammar! { item <<| sep }", "letp=grammar!{item<<|sep};"),
        ("let h = f <<| g <<| (5 |> add)", "leth=move|x|f(g((move|__hrs1|add(5,__hrs1))(x)));"),
        ("let x = 3\n    let h = (x |> add) <<| g", "leth=move|y|(move|__hrs1|add(x,__hrs1))(g(y));"),
        ("let v: Vec<i32> = vec! 1 2 <- into_iter$ <- map (f <<| g) <- collect$", ".map(move|x|f(g(x)))"),
        ("let b = 2 |> (g |>> f)", "letb=(move|x|f(g(x)))(2);"),
        ("let h = f |> g", "leth=g(f);"),
    ] {
        let r = run(h).unwrap();
        assert!(flat(&r).contains(rust), "{h}: {r}");
    }
    let e = run("let h = f <<| g |>> f").unwrap_err();
    assert!(e.contains("a composition reads one way"), "{e}");
    let e = run("let h = f ° g").unwrap_err();
    assert!(e.contains("`°` is the degree sign"), "{e}");
    // `hrs fmt` keeps every form as written.
    let src = format!("{pre}    let a = f <<| g\n    let b = g |>> f\n    let c = f ∘ g\n    let d = f • g\n    ()\n");
    assert_eq!(harsh_lang::fmt::format(&src), src);
}
