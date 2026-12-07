//! 0.13: invariants over the whole corpus, not one example each (the road to
//! 1.0, agreed 2026-12-05). A clean build and an incremental one write the
//! same Rust; spellings that mean the same thing give the same Rust; and
//! malformed input gets a message, never a crash.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.hrs` under `dir`, skipping generated trees.
fn hrs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(name.as_str(), "target" | "export" | ".hrs" | "node_modules" | "dist") {
                hrs_files(&p, out);
            }
        } else if name.ends_with(".hrs") {
            out.push(p);
        }
    }
}

/// The Harsh projects in the tree: a `Cargo.toml` with `.hrs` files under
/// its `src/`.
fn projects(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if !p.is_dir() || matches!(name.as_str(), "target" | "export" | ".hrs" | "node_modules" | "dist" | "tests") {
            continue;
        }
        if p.join("Cargo.toml").is_file() && p.join("src").is_dir() {
            let mut files = Vec::new();
            hrs_files(&p.join("src"), &mut files);
            if !files.is_empty() {
                out.push(p.clone());
            }
        }
        projects(&p, out);
    }
}

/// Copy a project without its generated trees.
fn copy_project(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), "target" | "export" | ".hrs" | "dist") {
            continue;
        }
        let (src, dst) = (e.path(), to.join(&name));
        if src.is_dir() {
            copy_project(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

/// Every generated Rust file of a project, by path under `export/src/`.
fn generated(project: &harsh_lang::driver::Project) -> BTreeMap<PathBuf, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.extension().map_or(false, |x| x == "rs") {
                out.insert(p.strip_prefix(base).unwrap().to_path_buf(), fs::read_to_string(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&project.gen_dir(), &project.gen_dir(), &mut out);
    out
}

/// For every Harsh project in the tree: a clean build, then an incremental
/// one after touching one source file (the others are not transpiled again),
/// then a clean one again, all write the same Rust. Projects that build a
/// proc-macro runner first (cargo compiling a crate) are left to the books'
/// builders.
#[test]
fn a_clean_build_and_an_incremental_one_agree_over_the_corpus_projects() {
    let mut found = Vec::new();
    projects(&root(), &mut found);
    found.sort();
    let scratch = std::env::temp_dir().join(format!("harsh-invariants-{}", std::process::id()));
    let mut checked = 0;
    let mut skipped = Vec::new();
    for (n, dir) in found.iter().enumerate() {
        let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
        if manifest.contains("proc") || dir.to_string_lossy().contains("proc_") {
            skipped.push(dir.clone());
            continue;
        }
        let copy = scratch.join(n.to_string());
        let _ = fs::remove_dir_all(&copy);
        copy_project(dir, &copy);
        let p = harsh_lang::driver::Project { root: copy.clone() };
        if p.transpile_only(false).is_err() {
            // A deliberate error page, or a project needing what a test
            // cannot give (a network); the books' builders cover those.
            skipped.push(dir.clone());
            continue;
        }
        let clean = generated(&p);
        // Touch one source, into the future: only it is stale.
        let mut files = Vec::new();
        hrs_files(&copy.join("src"), &mut files);
        files.sort();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::options().write(true).open(&files[0]).unwrap().set_modified(later).unwrap();
        p.transpile_only(false).unwrap();
        let incremental = generated(&p);
        assert_eq!(clean, incremental, "{}: the incremental build differs", dir.display());
        let _ = fs::remove_dir_all(copy.join("export"));
        let _ = fs::remove_dir_all(copy.join(".hrs"));
        p.transpile_only(false).unwrap();
        assert_eq!(clean, generated(&p), "{}: a second clean build differs", dir.display());
        checked += 1;
    }
    let _ = fs::remove_dir_all(&scratch);
    // A public clone has the website alone; the development tree has the
    // books' projects too. Whatever exists must be checked, not skipped.
    assert!(checked >= 1, "no project checked; skipped {skipped:?}");
    if root().join("book").join("sources").is_dir() {
        assert!(checked >= 20, "only {checked} projects checked; skipped {skipped:?}");
    }
}

fn rust(src: &str) -> String {
    harsh_lang::driver::transpile_str(src).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

/// Spellings that mean one thing give one Rust: the four ways to compose,
/// and a call written plainly or with pipes from both sides.
#[test]
fn equivalent_spellings_give_the_same_rust() {
    let fns = "fn trim (s: &str) -> String: s <- trim$ <- to_string$\nfn shout (s: String) -> String: s <- to_uppercase$\n\n";
    let compose = |e: &str| rust(&format!("{fns}fn main$:\n    let loud = {e}\n    println! \"{{}}\" (loud \" hi \")\n"));
    let forms = ["shout <<| trim", "trim |>> shout", "shout • trim", "shout ∘ trim"];
    let first = compose(forms[0]);
    for f in &forms[1..] {
        assert_eq!(compose(f), first, "`{f}` and `{}`", forms[0]);
    }
    let add = "fn add (x: i32) (y: i32) -> i32: x + y\n\n";
    let apply = |e: &str| rust(&format!("{add}fn main$:\n    let n = {e}\n    println! \"{{}}\" n\n"));
    assert_eq!(apply("1 |> add <| 2"), apply("add 1 2"), "a pipe from both sides and the plain call");
    // A partial and its call: the closure is called, the sum is the same.
    let partial = rust(&format!("{add}fn main$:\n    let f = 1 |> add\n    println! \"{{}}\" (f 2)\n"));
    assert!(partial.contains("move |__hrs1| add(1, __hrs1)"), "{partial}");
}

/// A small fixed-seed generator: the same mutations on every run, so a
/// failure is reproducible from its seed and file.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

/// One mutation of a source: delete, duplicate or swap words and lines,
/// drop or add a bracket, re-indent a line. Splits on whitespace boundaries
/// so a word is a token as often as not.
fn mutate(src: &str, g: &mut Lcg) -> String {
    let mut lines: Vec<String> = src.lines().map(String::from).collect();
    if lines.is_empty() {
        return src.to_string();
    }
    let l = g.below(lines.len());
    match g.below(8) {
        0 => {
            lines.remove(l);
        }
        1 => {
            let dup = lines[l].clone();
            lines.insert(l, dup);
        }
        2 => {
            let m = g.below(lines.len());
            lines.swap(l, m);
        }
        3 | 4 | 5 => {
            let mut words: Vec<&str> = lines[l].split(' ').collect();
            if words.len() > 1 {
                let a = g.below(words.len());
                match g.below(3) {
                    0 => {
                        words.remove(a);
                    }
                    1 => {
                        let b = g.below(words.len());
                        words.swap(a, b);
                    }
                    _ => {
                        let w = words[a];
                        words.insert(a, w);
                    }
                }
            }
            lines[l] = words.join(" ");
        }
        6 => {
            let line = &lines[l];
            let at = g.below(line.len() + 1);
            if line.is_char_boundary(at) {
                let c = ["(", ")", "[", "]", "{", "}", "|", ":", "\\", "\"", "'", "<-", "|>", "$", "~"][g.below(15)];
                lines[l] = format!("{}{}{}", &line[..at], c, &line[at..]);
            }
        }
        _ => {
            let line = lines[l].trim_start().to_string();
            lines[l] = format!("{}{}", " ".repeat(g.below(13)), line);
        }
    }
    lines.join("\n") + "\n"
}

/// `hrs` and `hrs fmt` over mutated corpus files: each answers with output
/// or an error, never a panic. 8 mutations of every file (more with
/// `HARSH_FUZZ_ROUNDS`), two at a time on some, from a fixed seed. A panic is reported with its seed, the file and
/// the mutated source.
#[test]
fn malformed_input_gets_a_message_never_a_crash() {
    let mut files = Vec::new();
    for d in ["examples", "book/sources/src", "by-example/sources/src", "patterns/sources/src", "nomicon/sources/src", "site/src"] {
        hrs_files(&root().join(d), &mut files);
    }
    files.sort();
    assert!(files.len() > 40, "{} files", files.len());
    // More with `HARSH_FUZZ_ROUNDS=64 cargo test --test invariants` (the
    // release script runs a deeper pass); 8 keeps `cargo test` quick.
    let rounds: u64 = std::env::var("HARSH_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(8).min(255);
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut failures = Vec::new();
    let mut runs = 0;
    for (n, f) in files.iter().enumerate() {
        let src = fs::read_to_string(f).unwrap();
        for k in 0..rounds {
            let seed = (n as u64) << 8 | k;
            let mut g = Lcg(seed);
            let mut m = mutate(&src, &mut g);
            if k % 2 == 1 {
                m = mutate(&m, &mut g);
            }
            runs += 1;
            // `HARSH_FUZZ_DUMP=dir`: write the inputs instead, for a run of
            // the binary on each under a time limit -- a hang or a runaway
            // allocation is a crash `catch_unwind` cannot see.
            if let Some(dir) = std::env::var_os("HARSH_FUZZ_DUMP") {
                let _ = fs::create_dir_all(&dir);
                fs::write(Path::new(&dir).join(format!("{seed}.hrs")), &m).unwrap();
                continue;
            }
            let t = m.clone();
            if std::panic::catch_unwind(move || {
                let _ = harsh_lang::driver::transpile_str(&t);
            })
            .is_err()
            {
                failures.push(format!("hrs, seed {seed}, {}\n{m}", f.display()));
                continue;
            }
            let t = m.clone();
            if std::panic::catch_unwind(move || {
                let _ = harsh_lang::fmt::format(&t);
            })
            .is_err()
            {
                failures.push(format!("hrs fmt, seed {seed}, {}\n{m}", f.display()));
            }
        }
    }
    std::panic::set_hook(hook);
    assert!(
        failures.is_empty(),
        "{} of {runs} mutated inputs crashed:\n{}",
        failures.len(),
        failures.iter().take(5).cloned().collect::<Vec<_>>().join("\n----\n")
    );
}

/// The crash the first fuzzing run found: a `struct` with no name read past
/// the end of its line. Now it is handed on, and rustc names the error.
#[test]
fn a_struct_with_no_name_is_not_a_crash() {
    for src in ["pub struct\n", "#[derive Debug]\npub struct\n", "struct\n", "pub (crate) union\n"] {
        let r = std::panic::catch_unwind(|| harsh_lang::driver::transpile_str(src));
        assert!(r.is_ok(), "{src:?} panicked");
    }
}

/// The hang the deep fuzzing run found: a macro whose expansion holds two
/// calls for each it consumes doubled the file on each pass and was killed
/// for memory long before the pass limit. A size limit stops it, by name.
#[test]
fn a_macro_that_grows_on_each_pass_is_stopped() {
    let src = "macro_rules~ sum\n    () => do: 0\n    ( ($h:expr) $( ($t:expr) )* ) => do:\n        $h + sum~ $( |$t )*\n\nfn main$:\n    println! \"{}\" (sum~ 1 2 3)\n";
    let started = std::time::Instant::now();
    let err = harsh_lang::driver::transpile_str(src).expect_err("a loop");
    assert!(err.to_string().contains("grew past"), "{err}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    let _ = harsh_lang::fmt::format(src);
}
