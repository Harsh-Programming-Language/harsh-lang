//! 0.12.1, after ChatGPT's review of 0.12.0. A partial application reads
//! its function's arity from the whole project: by the function's path, so
//! two `scale`s in two modules no longer overwrite each other, and a bare
//! name with two arities is refused rather than guessed. And an incremental
//! build writes the Rust a clean build writes: a change to one file's
//! signatures transpiles the files that use them again.

use std::fs;
use std::path::{Path, PathBuf};

fn t(src: &str) -> Result<String, String> {
    harsh_lang::driver::transpile_str(src).map_err(|e| e.to_string())
}

fn flat(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

const TWO_SCALES: &str = "mod first
    pub fn scale (x: i32) (y: i32) -> i32:
        x * y

mod second
    pub fn scale (x: i32) -> i32:
        x * 10

";

#[test]
fn a_path_names_the_function_whose_arity_is_read() {
    let r = t(&format!("{TWO_SCALES}fn main$:\n    let a = 3 |> first.scale\n    let b = 3 |> second.scale\n    let c = 3 |> crate.first.scale\n    ()\n")).unwrap();
    let f = flat(&r);
    assert!(f.contains("leta=move|__hrs1|first::scale(3,__hrs1);"), "{r}");
    assert!(f.contains("letb=second::scale(3);"), "{r}");
    assert!(f.contains("letc=move|__hrs1|crate::first::scale(3,__hrs1);"), "{r}");
}

#[test]
fn a_use_settles_a_bare_name() {
    let r = t(&format!("{TWO_SCALES}use first.scale\n\nfn main$:\n    let a = 2 |> scale\n    ()\n")).unwrap();
    assert!(flat(&r).contains("leta=move|__hrs1|scale(2,__hrs1);"), "{r}");
    let r = t(&format!("{TWO_SCALES}use second.{{scale as sc}}\n\nfn main$:\n    let a = 2 |> sc\n    ()\n")).unwrap();
    assert!(flat(&r).contains("leta=sc(2);"), "{r}");
}

#[test]
fn the_lines_own_module_settles_a_bare_name() {
    let src = "mod first
    pub fn scale (x: i32) (y: i32) -> i32:
        x * y

    pub fn twice (x: i32) -> i32:
        let s = 2 |> scale
        s x

mod second
    pub fn scale (x: i32) -> i32:
        x * 10

    pub fn go$ -> i32:
        5 |> scale

fn main$:
    ()
";
    let f = flat(&t(src).unwrap());
    assert!(f.contains("lets=move|__hrs1|scale(2,__hrs1);"), "{f}");
    assert!(f.contains("scale(5)}"), "{f}");
}

#[test]
fn two_globs_bringing_two_arities_are_refused() {
    // One glob brings in one `scale`: no ambiguity, as in Rust (until the
    // fourth review this was refused, for `second.scale` existing at all).
    let r = t(&format!("{TWO_SCALES}use first.*\n\nfn main$:\n    let a = 2 |> scale\n    ()\n")).unwrap();
    assert!(flat(&r).contains("leta=move|__hrs1|scale(2,__hrs1);"), "{r}");
    // Two globs bringing in two different `scale`s: Rust refuses the name,
    // and so does the pipe, naming both.
    let e = t(&format!("{TWO_SCALES}use first.*\nuse second.*\n\nfn main$:\n    let a = 2 |> scale\n    ()\n")).unwrap_err();
    assert!(
        e.contains("`scale` comes in through two globs with different numbers of parameters (`first.scale` takes 2, `second.scale` takes 1)")
            && e.contains("name it by its path, `first.scale`"),
        "{e}"
    );
}

#[test]
fn a_name_with_one_arity_needs_no_path() {
    let src = "mod first
    pub fn scale (x: i32) (y: i32) -> i32:
        x * y

use first.*

fn main$:
    let a = 2 |> scale
    ()
";
    assert!(flat(&t(src).unwrap()).contains("leta=move|__hrs1|scale(2,__hrs1);"));
}

#[test]
fn methods_of_two_types_are_two_functions() {
    // Two `new`s with different arities make the bare name ambiguous; the
    // type's path settles each.
    let src = "struct A
    x: i32

struct B

impl A
    fn new (x: i32) -> A:
        A\\ x = x

impl B
    fn new$ -> B:
        B

fn main$:
    let a = 1 |> A.new
    ()
";
    assert!(flat(&t(src).unwrap()).contains("leta=A::new(1);"));
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("harsh-arities-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"inc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        Scratch(fs::canonicalize(&dir).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn transpile(dir: &Path, clean: bool) -> String {
    if clean {
        let _ = fs::remove_dir_all(dir.join("export"));
        let _ = fs::remove_dir_all(dir.join(".hrs"));
    }
    let p = harsh_lang::driver::Project { root: dir.to_path_buf() };
    p.transpile_only(false).unwrap();
    fs::read_to_string(p.gen_dir().join("main.rs")).unwrap()
}

#[test]
fn an_incremental_build_writes_what_a_clean_build_writes() {
    let s = Scratch::new("incremental");
    let util = |params: &str| format!("pub fn combine {params} -> i32:\n    a + b\n");
    fs::write(s.0.join("src/util.hrs"), util("(a: i32) (b: i32)")).unwrap();
    fs::write(s.0.join("src/main.hrs"), "mod util\n\nfn main$:\n    let f = 1 |> util.combine\n    println! \"{}\" (f 2)\n").unwrap();
    // A source written in the same clock tick as its output counts as stale
    // (`>=`, the safe side), which would hide the bug: the sources are older.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let first = transpile(&s.0, true);
    assert!(flat(&first).contains("letf=move|__hrs1|util::combine(1,__hrs1);"), "{first}");
    // Only `util.hrs` changes: a third parameter. `main.hrs`, untouched,
    // must be transpiled again.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    fs::write(s.0.join("src/util.hrs"), util("(a: i32) (b: i32) (c: i32)")).unwrap();
    let incremental = transpile(&s.0, false);
    let clean = transpile(&s.0, true);
    assert_eq!(incremental, clean);
    assert!(flat(&clean).contains("move|__hrs1,__hrs2|util::combine(1,__hrs1,__hrs2)"), "{clean}");
}

// ChatGPT's second review (of 0.12.1, 2026-12-05) found four more cases,
// each reproduced before it was fixed: a renamed import, imports local to a
// function, and an outside function lent a project function's arity, by an
// import or by its path. Each program below is transpiled, compiled with
// rustc and run: a plain call and a closure can both look right in the
// Rust, and only the run tells them apart (the first `use` test passed by
// coincidence, renaming a one-parameter function).

/// Transpile, compile with rustc, run; the program's output.
fn run(name: &str, src: &str) -> String {
    let rust = t(src).unwrap_or_else(|e| panic!("{name}: {e}"));
    let dir = std::env::temp_dir().join(format!("harsh-arities-run-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.rs"), &rust).unwrap();
    let out = std::process::Command::new("rustc")
        .args(["--edition", "2021", "-A", "warnings", "-o"])
        .arg(dir.join("prog"))
        .arg(dir.join("main.rs"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{name}: rustc refused\n{rust}\n{}", String::from_utf8_lossy(&out.stderr));
    let ran = std::process::Command::new(dir.join("prog")).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    // A program that prints the right line and then fails must not pass.
    assert!(ran.status.success(), "{name}: the program failed\n{}", String::from_utf8_lossy(&ran.stderr));
    String::from_utf8_lossy(&ran.stdout).to_string()
}

#[test]
fn a_renamed_import_lends_its_functions_arity() {
    for using in ["use first.{scale as multiply}", "use first.scale as multiply"] {
        let src = format!("mod first\n    pub fn scale (x: i32) (y: i32) -> i32:\n        x * y\n\n{using}\n\nfn main$:\n    let double = 2 |> multiply\n    println! \"{{}}\" (double 5)\n");
        assert_eq!(run("alias", &src), "10\n", "{using}");
    }
    // Inside a module, from its parent's function.
    let src = "mod first
    pub fn scale (x: i32) (y: i32) -> i32:
        x * y

mod inner
    use super.first.{scale as multiply}

    pub fn go$ -> i32:
        let double = 2 |> multiply
        double 5

fn main$:
    println! \"{}\" (inner.go$)
";
    assert_eq!(run("nested_alias", src), "10\n");
}

#[test]
fn an_import_in_a_function_is_that_functions() {
    let body = |first: bool| {
        let main = "fn main$:\n    use first.scale\n    let double = 2 |> scale\n    println! \"{}\" (double 5)\n    other$\n";
        let other = "fn other$:\n    use second.scale\n    let n = 2 |> scale\n    println! \"{}\" n\n";
        let (a, b) = if first { (main, other) } else { (other, main) };
        format!("{TWO_SCALES}{a}\n{b}")
    };
    // In either order: the order of the functions changes nothing.
    assert_eq!(run("local_use", &body(true)), "10\n20\n");
    assert_eq!(run("local_use_reordered", &body(false)), "10\n20\n");
    // Nor does a block's import leak into its sibling.
    let src = format!("{TWO_SCALES}fn main$:\n    if true:\n        use first.scale\n        let f = 2 |> scale\n        println! \"{{}}\" (f 5)\n    if true:\n        use second.scale\n        let n = 2 |> scale\n        println! \"{{}}\" n\n");
    assert_eq!(run("block_use", &src), "10\n20\n");
}

#[test]
fn an_outside_function_never_borrows_a_project_functions_arity() {
    // A project `max` of one parameter beside `std.cmp.max` of two: the
    // imported and the qualified `max` are unknown to Harsh, the call is
    // the atoms given, and rustc checks it.
    let other = "mod other\n    pub fn max (x: i32) -> i32:\n        x\n\n";
    let imported = format!("{other}use std.cmp.max\n\nfn main$:\n    let result = 2 |> max <| 5\n    println! \"{{}}\" result\n");
    assert_eq!(run("imported_max", &imported), "5\n");
    let qualified = format!("{other}fn main$:\n    let result = 2 |> std.cmp.max <| 5\n    println! \"{{}}\" result\n");
    assert_eq!(run("qualified_max", &qualified), "5\n");
    // Through an imported module, too.
    let module = format!("{other}use std.cmp\n\nfn main$:\n    let result = 2 |> cmp.max <| 5\n    println! \"{{}}\" result\n");
    assert_eq!(run("module_max", &module), "5\n");
}

#[test]
fn the_reported_programs_still_run() {
    // The first review's program, by path.
    let src = format!("{TWO_SCALES}fn main$:\n    let double = 2 |> first.scale\n    println! \"{{}}\" (double 5)\n");
    assert_eq!(run("by_path", &src), "10\n");
}

/// ChatGPT's third review (of the rebuilt 0.12.1): an unused local module
/// whose path ended like an outside crate's function lent it its arity --
/// `spare.vendor.stats.max`, one parameter, against the `vendor` crate's
/// `vendor.stats.max`, two -- and a valid call was refused. A path is read as
/// Rust reads it, from the line's module, so the local one is never reached.
/// Run through `hrs run`, with a Rust path dependency, in both spellings,
/// with and without the local module.
#[test]
fn a_dependencys_function_is_not_a_local_module_with_the_same_ending() {
    let s = Scratch::new("vendor");
    // Not inside the scratch package: cargo would take it for a workspace.
    let _ = fs::remove_file(s.0.join("Cargo.toml"));
    let vendor = s.0.join("vendor");
    fs::create_dir_all(vendor.join("src")).unwrap();
    fs::write(vendor.join("Cargo.toml"), "[package]\nname = \"vendor\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    fs::write(vendor.join("src/lib.rs"), "pub mod stats {\n    pub fn max(x: i32, y: i32) -> i32 { x.max(y) }\n}\n").unwrap();
    let app = s.0.join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nvendor = { path = \"../vendor\" }\n").unwrap();
    let spare = "mod spare\n    pub mod vendor\n        pub mod stats\n            pub fn max (x: i32) -> i32:\n                x\n\n";
    let qualified = "fn main$:\n    let result = 2 |> vendor.stats.max <| 5\n    println! \"{}\" result\n";
    let imported = "use vendor.stats.max\n\nfn main$:\n    let result = 2 |> max <| 5\n    println! \"{}\" result\n";
    for (name, body) in [("qualified", qualified), ("imported", imported)] {
        for with_spare in [false, true] {
            let src = if with_spare { format!("{spare}{body}") } else { body.to_string() };
            fs::write(app.join("src/main.hrs"), &src).unwrap();
            let out = std::process::Command::new(env!("CARGO_BIN_EXE_hrs"))
                .args(["run", "--quiet"])
                .current_dir(&app)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name}, spare {with_spare}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            // `hrs` reports rustc's warnings beside the program's output.
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            assert!(stdout.lines().any(|l| l == "5"), "{name}, spare {with_spare}: {stdout}");
        }
    }
}

// ChatGPT's fourth review: the arity came from a declaration the name did not
// reach. A local closure took an unrelated module's `scale`'s count; and,
// after the third review's fix, a glob was not read at all, so `ops.scale`
// through `use math.*` lost the closure 0.12.0 wrote. Its two rules are the
// tests.

/// An unreachable declaration cannot change a pipe: adding or renaming a
/// same-named function outside the caller's scope changes nothing.
#[test]
fn an_unreachable_declaration_changes_no_pipe() {
    let body = "fn main$:\n    let scale = |x: i32| x * 10\n    let n = 2 |> scale\n    println! \"{}\" n\n";
    let other = |name: &str| format!("mod other\n    pub fn {name} (x: i32) (y: i32) -> i32:\n        x * y\n\n");
    assert_eq!(run("local_alone", body), "20\n");
    assert_eq!(run("local_beside_scale", &format!("{}{body}", other("scale"))), "20\n");
    assert_eq!(run("local_beside_other", &format!("{}{body}", other("different"))), "20\n");
    // A parameter shadows the same way.
    let param = format!("{}fn apply (scale: fn (i32) -> i32) -> i32:\n    2 |> scale\n\nfn ten (x: i32) -> i32:\n    x * 10\n\nfn main$:\n    println! \"{{}}\" (apply ten)\n", other("scale"));
    assert_eq!(run("parameter", &param), "20\n");
}

/// Equivalent visible paths give equivalent partial application: the same
/// function by its path, an import, an alias, a glob of its module and a
/// glob that brings in its module.
#[test]
fn every_way_of_reaching_a_function_gives_the_same_pipe() {
    let math = "mod math\n    pub mod ops\n        pub fn scale (x: i32) (y: i32) -> i32:\n            x * y\n\n";
    for (way, head, callee) in [
        ("path", "", "math.ops.scale"),
        ("import", "use math.ops.scale\n\n", "scale"),
        ("alias", "use math.ops.{scale as times}\n\n", "times"),
        ("glob", "use math.ops.*\n\n", "scale"),
        ("module_glob", "use math.*\n\n", "ops.scale"),
        ("aliased_glob", "use math as m\nuse m.*\n\n", "ops.scale"),
        ("chained_glob", "use alias.*\nuse m as alias\nuse math as m\n\n", "ops.scale"),
    ] {
        let src = format!("{math}{head}fn main$:\n    let double = 2 |> {callee}\n    println! \"{{}}\" (double 5)\n");
        assert_eq!(run(way, &src), "10\n", "{way}");
    }
}

#[test]
fn an_inner_import_hides_an_outer_local_only_within_its_block() {
    let src = "mod math
    pub fn scale (x: i32) (y: i32) -> i32:
        x * y

fn main$:
    let scale = |x: i32| x * 10
    if true:
        use math.scale
        let double = 2 |> scale
        println! \"{}\" (double 5)
        let scale = |x: i32| x + 3
        println! \"{}\" (2 |> scale)
    println! \"{}\" (2 |> scale)
";
    assert_eq!(run("lexical_import", src), "10\n5\n20\n");
}

#[test]
fn a_glob_uses_the_alias_at_its_declaration() {
    let src = "mod first
    pub mod ops
        pub fn scale (x: i32) (y: i32) -> i32:
            x * y

mod second
    pub mod ops
        pub fn scale (x: i32) -> i32:
            x * 10

use first as m
use m.*

fn main$:
    use second as m
    let f = 2 |> ops.scale
    println! \"{}\" (f 5)
    println! \"{}\" (2 |> m.ops.scale)
";
    assert_eq!(run("glob_site", src), "10\n20\n");
}

#[test]
fn a_function_body_import_can_hide_a_parameter() {
    let src = "mod math
    pub fn scale (x: i32) (y: i32) -> i32:
        x * y

fn apply (scale: fn (i32) -> i32) -> i32:
    use math.scale
    let double = 2 |> scale
    double 5

fn ten (x: i32) -> i32: x * 10

fn main$:
    println! \"{}\" (apply ten)
";
    assert_eq!(run("body_import", src), "10\n");
}

#[test]
fn a_partial_belongs_to_the_let_that_created_it() {
    let src = "fn add3 (x: i32) (y: i32) (z: i32) -> i32:
    x + y + z

fn unused$:
    let f = 1 |> add3
    ()

fn main$:
    let f = |x: i32| x * 10
    println! \"{}\" (2 |> f)
    let f = 1 |> add3
    if true:
        let f = |x: i32| x + 3
        println! \"{}\" (2 |> f)
    let f = 2 |> f
    println! \"{}\" (3 |> f)
";
    assert_eq!(run("partial_binding", src), "20\n5\n6\n");
}

#[test]
fn a_parameter_shadows_a_function_of_its_name_wherever_it_stands() {
    // The function `scale` takes two parameters; the parameter `scale` one.
    // The pipe must call the parameter, at the top level, in a `mod` (inside
    // a nested block) and in an `impl`. These held in 0.12.1 and are pinned
    // because 0.12.2 changed how a parameter's depth is counted.
    let top = "fn scale (x: i32) (y: i32) -> i32: x * y

fn apply (scale: fn (i32) -> i32) -> i32:
    2 |> scale

fn ten (x: i32) -> i32: x * 10

fn main$:
    println! \"{}\" (apply ten)
";
    let in_mod = "mod inner
    pub fn scale (x: i32) (y: i32) -> i32: x * y
    pub fn apply (scale: fn (i32) -> i32) -> i32:
        if true:
            2 |> scale
        else:
            0

fn ten (x: i32) -> i32: x * 10

fn main$:
    println! \"{}\" (inner.apply ten)
";
    let in_impl = "struct S

impl S
    fn scale (x: i32) (y: i32) -> i32: x * y
    fn apply (&self) (scale: fn (i32) -> i32) -> i32:
        2 |> scale

fn ten (x: i32) -> i32: x * 10

fn main$:
    println! \"{}\" (S <- apply ten)
";
    for (name, src) in [("param_top", top), ("param_mod", in_mod), ("param_impl", in_impl)] {
        assert_eq!(run(name, src), "20\n", "{name}");
    }
}

#[test]
fn a_partial_in_one_block_is_not_its_siblings() {
    // 0.12.1 kept partials by name for the whole file: the second block's
    // `2 |> f` was read as a partial of `add3` and did not compile.
    let src = "fn add3 (x: i32) (y: i32) (z: i32) -> i32: x + y + z

fn main$:
    if true:
        let f = 1 |> add3
        println! \"{}\" (f 2 3)
    else:
        ()
    if true:
        let f = |x: i32| x * 10
        println! \"{}\" (2 |> f)
";
    assert_eq!(run("sibling_partial", src), "6\n20\n");
}

// 0.13: the resolver's remaining cases, from section 5 of ChatGPT's second
// review of 0.12.1 and its note on 0.12.2. Each program is compiled and run.

#[test]
fn a_closure_parameter_is_a_local() {
    // `scale` the parameter takes one argument; `scale` the function two.
    // 0.12.2 lent the function's count: `move |__hrs1| scale(2, __hrs1)`.
    let src = "fn scale (x: i32) (y: i32) -> i32: x * y

fn main$:
    let apply = |scale: fn (i32) -> i32| (2 |> scale)
    println! \"{}\" (apply (|x: i32| x * 10))";
    assert_eq!(run("closure_param", src), "20\n");
    // The body beneath the head: the names are bound in the block it opens.
    let block = "fn scale (x: i32) (y: i32) -> i32: x * y

fn apply (f: impl Fn (fn (i32) -> i32) -> i32) -> i32:
    f (|x: i32| x * 10)

fn main$:
    let n = apply (|scale|:
        let k = 2 |> scale
        k + 1)
    println! \"{}\" n";
    assert_eq!(run("closure_param_block", block), "21\n");
}

#[test]
fn a_reexport_is_followed_to_its_function() {
    // `pub use` in another module: by path, through a `use`, through a glob
    // re-export, and renamed. 0.12.2 found none of them: `api::scale(2)`.
    for (name, src) in [
        ("reexport_path", "mod inner
    pub fn scale (x: i32) (y: i32) -> i32: x * y

mod api
    pub use super.inner.scale

fn main$:
    let double = 2 |> api.scale
    println! \"{}\" (double 5)
"),
        ("reexport_use", "mod inner
    pub fn scale (x: i32) (y: i32) -> i32: x * y

mod api
    pub use super.inner.scale

use api.scale

fn main$:
    let double = 2 |> scale
    println! \"{}\" (double 5)
"),
        ("reexport_glob", "mod inner
    pub fn scale (x: i32) (y: i32) -> i32: x * y

mod api
    pub use super.inner.*

fn main$:
    let double = 2 |> api.scale
    println! \"{}\" (double 5)
"),
        ("reexport_as", "mod inner
    pub fn scale (x: i32) (y: i32) -> i32: x * y

mod api
    pub use super.inner.scale as times

fn main$:
    let double = 2 |> api.times
    println! \"{}\" (double 5)
"),
    ] {
        assert_eq!(run(name, src), "10\n", "{name}");
    }
}

#[test]
fn a_glob_brings_in_only_what_it_can_see() {
    // A private `second.scale` and a `pub(super)` `outer.inner.scale` are not
    // brought in by a glob at the crate root, as in Rust: the one `scale` is
    // `first.scale`. 0.12.2 refused both, "comes in through two globs".
    assert_eq!(run("private_glob", "mod first
    pub fn scale (x: i32) (y: i32) -> i32: x * y

mod second
    fn scale (x: i32) -> i32: x * 10
    pub fn unit$ -> i32: scale 1

use first.*
use second.*

fn main$:
    let double = 2 |> scale
    println! \"{} {}\" (double 5) (unit$)
"), "10 10\n");
    assert_eq!(run("super_glob", "mod outer
    pub mod inner
        pub (super) fn scale (x: i32) -> i32: x * 10
    pub fn call$ -> i32: inner.scale 2

mod first
    pub fn scale (x: i32) (y: i32) -> i32: x * y

use first.*
use outer.inner.*

fn main$:
    let double = 2 |> scale
    println! \"{} {}\" (double 5) (outer.call$)
"), "10 20\n");
    // Visible to both globs, `pub (crate)`: two arities, refused as before
    // (rustc refuses the name too).
    let both = "mod outer
    pub mod inner
        pub (crate) fn scale (x: i32) -> i32: x * 10
    pub fn call$ -> i32: inner.scale 2

mod first
    pub fn scale (x: i32) (y: i32) -> i32: x * y

use first.*
use outer.inner.*

fn main$:
    let double = 2 |> scale
    println! \"{} {}\" (double 5) (outer.call$)
";
    let err = t(both).expect_err("two visible globs");
    assert!(err.contains("two globs"), "{err}");
}

#[test]
fn a_childs_glob_sees_its_parents_private_items() {
    // `use super.*` in a child module (the `mod tests` pattern) brings in the
    // parent's private functions and its private imports. The function held
    // in 0.12.2; the import did not.
    assert_eq!(run("child_glob", "mod math
    fn scale (x: i32) (y: i32) -> i32: x * y
    pub mod inner
        use super.*
        pub fn double$ -> i32:
            let f = 2 |> scale
            f 5

fn main$:
    println! \"{}\" (math.inner.double$)
"), "10\n");
    assert_eq!(run("child_glob_import", "mod first
    pub fn scale (x: i32) (y: i32) -> i32: x * y

mod math
    use crate.first.scale
    pub mod inner
        use super.*
        pub fn double$ -> i32:
            let f = 2 |> scale
            f 5

fn main$:
    println! \"{}\" (math.inner.double$)
"), "10\n");
}

#[test]
fn a_function_a_macro_makes_stays_unknown() {
    // `make! made` declares `made` with two parameters; Harsh cannot see it,
    // so the pipe is a plain call with what it was given -- and an unrelated
    // `other.made` of one parameter lends nothing.
    assert_eq!(run("macro_made", "macro_rules! make {
    ($n:ident) => { fn $n(x: i32, y: i32) -> i32 { x * y } };
}

make! made

mod other
    pub fn made (x: i32) -> i32: x

fn main$:
    let r = 2 |> made <| 5
    println! \"{}\" r
"), "10\n");
}

#[test]
fn each_cargo_target_is_a_crate_of_its_own() {
    // A library and two binaries: each binary's own `scale` is its own, and
    // a binary reaches the library's by the crate's name, `demo.scale`, or
    // through `use demo.scale`. 0.12.2 gave every root file the module ``,
    // so the three `scale`s shared one key and the file read last lent its
    // count to all; `demo.scale` was unknown.
    let s = Scratch::new("targets");
    fs::write(s.0.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    fs::create_dir_all(s.0.join("src/bin")).unwrap();
    fs::write(s.0.join("src/lib.hrs"), "pub mod util\n\npub fn scale (x: i32) (y: i32) -> i32: x * y\n").unwrap();
    fs::write(s.0.join("src/util.hrs"), "pub fn twice (x: i32) (y: i32) -> i32: 2 * x * y\n").unwrap();
    fs::write(
        s.0.join("src/main.hrs"),
        "fn scale (x: i32) -> i32: x * 10\n\nfn main$:\n    let a = 2 |> scale\n    let d = 2 |> demo.scale\n    let t = 1 |> demo.util.twice\n    println! \"{} {} {}\" a (d 5) (t 3)\n",
    )
    .unwrap();
    fs::write(
        s.0.join("src/bin/other.hrs"),
        "use demo.scale as lib_scale\n\nfn scale (x: i32) (y: i32) (z: i32) -> i32: x + y + z\n\nfn main$:\n    let f = 2 |> scale\n    let d = 3 |> lib_scale\n    println! \"{} {}\" (f 3 4) (d 4)\n",
    )
    .unwrap();
    for (bin, want) in [("demo", "20 10 6"), ("other", "9 12")] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_hrs"))
            .args(["run", "--quiet", "--bin", bin])
            .current_dir(&s.0)
            .output()
            .unwrap();
        assert!(out.status.success(), "{bin}: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(stdout.lines().any(|l| l == want), "{bin}: {stdout}");
    }
}

// 0.14.2 regressions: exercise the real compiler and the resulting programs.
#[test]
fn closure_siblings_resolve_at_the_use_site() {
    let src = r#"pub fn scale (x: i32) (y: i32) -> i32: x * y

fn main$:
    let pair = ((2 |> scale), (|scale: i32| scale + 1))
    let (twice, inc) = pair
    println! "{} {}" (twice 5) (inc 5)
"#;
    assert_eq!(run("closure_siblings", src), "10 6\n");
    let swapped = src.replace("((2 |> scale), (|scale: i32| scale + 1))", "((|scale: i32| scale + 1), (2 |> scale))").replace("(twice, inc)", "(inc, twice)");
    assert_eq!(run("swapped_closures", &swapped), "10 6\n");
}

#[test]
fn private_module_resolve_at_the_use_site() {
    let src = r#"mod first
    pub mod ops
        pub fn scale (x: i32) (y: i32) -> i32: x * y

mod second
    mod ops
        pub fn scale (x: i32) -> i32: x

fn main$:
    use first.*
    use second.*
    let f = 2 |> ops.scale
    println! "{}" (f 5)
"#;
    assert_eq!(run("private_module", src), "10\n");
}

fn project_output(dir: &Path) -> String {
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_hrs"))
        .args(["run", "--quiet"]).current_dir(dir).output().unwrap();
    assert!(result.status.success(), "{}{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn a_binary_owns_the_modules_it_declares_even_beside_a_library() {
    let s = Scratch::new("module_owners");
    let src = s.0.join("src");
    fs::create_dir(src.join("math")).unwrap();
    fs::write(src.join("lib.hrs"), "pub fn marker$ -> i32: 1\n").unwrap();
    fs::write(src.join("main.hrs"), "mod math\nfn main$:\n    let f = 2 |> math.ops.scale\n    println! \"{}\" (f 5)\n").unwrap();
    fs::write(src.join("math/mod.hrs"), "pub mod ops\n").unwrap();
    let scale = src.join("math/ops.hrs");
    fs::write(&scale, "pub fn scale (x: i32) (y: i32) -> i32: x * y\n").unwrap();
    assert!(project_output(&s.0).lines().any(|s| s == "10"));
    // Both roots now declare exactly the same source tree.
    fs::write(src.join("lib.hrs"), "pub mod math\n").unwrap();
    assert!(project_output(&s.0).lines().any(|s| s == "10"));
    fs::write(&scale, "pub fn scale (x: i32) -> i32: x * 3\n").unwrap();
    fs::write(src.join("main.hrs"), "mod math\nfn main$:\n    println! \"{}\" (2 |> math.ops.scale)\n").unwrap();
    assert!(project_output(&s.0).lines().any(|s| s == "6"));
    assert_eq!(transpile(&s.0, false), transpile(&s.0, true));
}

#[test]
fn moving_a_file_between_targets_invalidates_its_generated_rust() {
    let s = Scratch::new("owner_swap");
    let src = s.0.join("src");
    let shared = src.join("shared.hrs");
    fs::write(&shared, "pub fn work$:\n    let _f = 2 |> crate.scale\n").unwrap();
    // Keep the unchanged file older than its output on coarse file systems.
    fs::File::open(&shared).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    let project = harsh_lang::driver::Project { root: s.0.clone() };
    let generated = project.gen_dir().join("shared.rs");
    let write_roots = |library: &str, binary: &str| {
        fs::write(src.join("lib.hrs"), format!("{library}fn scale (x: i32) (y: i32) -> i32: x * y\n")).unwrap();
        fs::write(src.join("main.hrs"), format!("{binary}fn scale (x: i32) -> i32: x\nfn main$: shared.work$\n")).unwrap();
    };
    let inline = "mod shared\n    pub fn work$: ()\n";
    let external = "mod shared\n";
    write_roots(external, inline);
    project.transpile_only(false).unwrap();
    assert!(flat(&fs::read_to_string(&generated).unwrap()).contains("move|__hrs1|crate::scale(2,__hrs1)"));
    write_roots(inline, external);
    project.transpile_only(false).unwrap();
    let incremental = fs::read_to_string(&generated).unwrap();
    project.transpile_only(true).unwrap();
    assert_eq!(incremental, fs::read_to_string(generated).unwrap());
    assert!(flat(&incremental).contains("let_f=crate::scale(2);"));
}

#[test]
fn a_librarys_crate_private_items_stay_out_of_a_binarys_globs() {
    let s = Scratch::new("crate_visibility");
    fs::write(s.0.join("src/lib.hrs"), "pub (crate) fn scale (x: i32) -> i32: x\n").unwrap();
    fs::write(s.0.join("src/main.hrs"), r#"mod other
    pub fn scale (x: i32) (y: i32) -> i32: x * y

fn main$:
    use inc.*
    use crate.other.*
    let f = 2 |> scale
    println! "{}" (f 5)
"#).unwrap();
    assert!(project_output(&s.0).lines().any(|s| s == "10"));
    fs::write(s.0.join("src/lib.hrs"), "pub fn scale (x: i32) -> i32: x\n").unwrap();
    let p = harsh_lang::driver::Project { root: s.0.clone() };
    assert!(p.transpile_only(false).unwrap_err().contains("two globs"));
}

#[test]
fn a_reexports_private_path_is_resolved_in_its_declaring_module() {
    let s = Scratch::new("private_alias_export");
    fs::write(s.0.join("src/lib.hrs"), r#"mod internal
    pub mod math
        pub fn times (x: i32) (y: i32) -> i32: x * y
        pub (crate) fn scale (x: i32) -> i32: x

pub mod facade
    use crate.internal as hidden
    use hidden.math as ops
    pub use ops.times as named
    pub use ops.*
"#).unwrap();
    fs::write(s.0.join("src/main.hrs"), r#"mod local
    pub fn scale (x: i32) (y: i32) -> i32: x * y

fn main$:
    use inc.facade.*
    use crate.local.*
    let a = 2 |> inc.facade.named
    let b = 3 |> times
    let c = 4 |> scale
    println! "{} {} {}" (a 5) (b 5) (c 5)
"#).unwrap();
    assert!(project_output(&s.0).lines().any(|s| s == "10 15 20"));
}

#[test]
fn a_shared_file_reports_pipes_that_need_two_different_outputs() {
    let s = Scratch::new("shared_lowering");
    let src = s.0.join("src");
    fs::write(src.join("main.hrs"), "mod shared\nfn scale (x: i32) -> i32: x\nfn main$: ()\n").unwrap();
    fs::write(src.join("lib.hrs"), "mod shared\nfn scale (x: i32) (y: i32) -> i32: x * y\n").unwrap();
    fs::write(src.join("shared.hrs"), "pub fn example$:\n    let v = 2 |> crate.scale\n").unwrap();
    let project = harsh_lang::driver::Project { root: s.0.clone() };
    assert!(project.transpile_only(false).unwrap_err().contains("different Rust in shared module contexts"));
}

// 1.0.0-rc.1 (the user's ruling, 6 December): `pub (in path)` with a
// relative path is read as Rust reads it. Until then anything but
// `crate`, `super`, `self` and `in crate.…` was taken as private, so a glob
// that could see the function missed it and the pipe became a plain call.
#[test]
fn pub_in_a_relative_path_is_read_as_rust_reads_it() {
    let src = r#"mod a
    pub mod x
        pub mod y
            pub (in super.super) fn scale (x: i32) (y: i32) -> i32: x * y

        pub fn run$ -> i32:
            use crate.a.x.y.*
            let f = 2 |> scale
            f 5

fn main$:
    println! "{}" (a.x.run$)
"#;
    assert_eq!(run("pub_in_super_super", src), "10\n");
    // `pub (in super)` from `a.x.y`: visible in `a.x`, where `run` is.
    let src = r#"mod a
    pub mod x
        pub mod y
            pub (in super) fn scale (x: i32) (y: i32) -> i32: x * y

        pub fn run$ -> i32:
            use crate.a.x.y.*
            let f = 2 |> scale
            f 5

fn main$:
    println! "{}" (a.x.run$)
"#;
    assert_eq!(run("pub_in_super", src), "10\n");
    // The control: `pub (in super)` stops at `a.x`, so from `a` the glob
    // sees only the other `scale`.
    let src = r#"mod a
    pub mod x
        pub mod y
            pub (in super) fn scale (x: i32) (y: i32) -> i32: x * y

    pub mod z
        pub fn scale (x: i32) -> i32: x * 3

    pub fn run$ -> i32:
        use crate.a.x.y.*
        use crate.a.z.*
        2 |> scale

fn main$:
    println! "{}" (a.run$)
"#;
    assert_eq!(run("pub_in_super_control", src), "6\n");
}
