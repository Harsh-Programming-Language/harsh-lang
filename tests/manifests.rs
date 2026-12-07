//! 0.14: manifests are read and edited as TOML, not as lines (ChatGPT's
//! finding 5 on 0.12.0). Each test holds a form TOML allows that the
//! line-based reading of 0.13 got wrong.

use harsh_lang::driver;
use std::fs;
use std::path::PathBuf;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("harsh-manifests-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(fs::canonicalize(&dir).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A Harsh library beside a Harsh program, the program's dependency on it
/// written in two forms TOML allows: a table of its own, and an inline
/// table without spaces. 0.13 found neither: the library was not
/// transpiled (`[dependencies]` read line by line, a table's header
/// unmatched) and its path was left relative in `export/Cargo.toml` (only
/// `path = "` with spaces was rewritten).
#[test]
fn a_harsh_library_reached_by_any_toml_form_is_built() {
    for (name, dep) in [
        ("table", "[dependencies.mylib]\npath = \"../mylib\"\n"),
        ("tight", "[dependencies]\nmylib = { path=\"../mylib\" }\n"),
        ("dotted", "[dependencies]\nmylib.path = \"../mylib\"\n"),
    ] {
        let s = Scratch::new(&format!("lib-{name}"));
        let lib = s.0.join("mylib");
        fs::create_dir_all(lib.join("src")).unwrap();
        fs::write(lib.join("Cargo.toml"), "[package]\nname = \"mylib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        fs::write(lib.join("src/lib.hrs"), "pub fn triple (x: i32) -> i32: x * 3\n").unwrap();
        let app = s.0.join("app");
        fs::create_dir_all(app.join("src")).unwrap();
        fs::write(app.join("Cargo.toml"), format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{dep}")).unwrap();
        fs::write(app.join("src/main.hrs"), "fn main$:\n    println! \"{}\" (mylib.triple 4)\n").unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_hrs")).args(["run", "--quiet"]).current_dir(&app).output().unwrap();
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.lines().any(|l| l == "12"), "{name}: {stdout}");
    }
}

/// A value followed by a comment, `version = "1.0" # stable`: 0.13 read
/// `1.0" # stable`.
#[test]
fn a_comment_after_a_value_is_not_the_value() {
    let m = "[package]\nname = \"demo\" # the app\nversion = \"1.2.0\" # stable\nedition = \"2021\"\n";
    assert_eq!(harsh_lang::procmac::package_name(m).as_deref(), Some("demo"));
    assert_eq!(driver::package_version_of(m).as_deref(), Some("1.2.0"));
}

/// `Hrs.toml` read as TOML: a quoted key and a dotted one name `hrs_std`
/// as plainly as `hrs_std = "0.1"` does.
#[test]
fn hrs_toml_names_a_crate_in_any_form() {
    for (name, deps) in [
        ("plain", "hrs_std = \"0.1\"\n"),
        ("quoted", "\"hrs_std\" = \"0.1\"\n"),
        ("dotted", "hrs_std.version = \"0.1\"\n"),
        ("inline", "hrs_std = { version = \"0.1\" } # the standard library\n"),
    ] {
        let s = Scratch::new(&format!("hrs-{name}"));
        fs::write(s.0.join("Hrs.toml"), format!("[package]\ncargo = \"Cargo.toml\"\n\n[dependencies]\n{deps}")).unwrap();
        let m = driver::read_hrs_manifest(&s.0).unwrap().unwrap();
        assert_eq!(m.deps.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["hrs_std"], "{name}");
        assert!(driver::lists_hrs_std(&s.0), "{name}");
    }
    // A table of its own.
    let s = Scratch::new("hrs-table");
    fs::write(s.0.join("Hrs.toml"), "[dependencies.hrs_std]\nversion = \"0.1\"\n").unwrap();
    assert!(driver::lists_hrs_std(&s.0));
    // Anything but `[package]` and `[dependencies]` is still refused.
    fs::write(s.0.join("Hrs.toml"), "[dependencies]\nhrs_std = \"0.1\"\n\n[features]\nx = []\n").unwrap();
    let e = driver::read_hrs_manifest(&s.0).err().unwrap();
    assert!(e.contains("`[features]` is not a table of Hrs.toml"), "{e}");
}

/// `hrs add` sees a crate already there in any form, and keeps the file's
/// comments and layout when it adds one.
#[test]
fn hrs_add_sees_every_form_and_keeps_the_file() {
    for present in ["[dependencies.hrs_std]\nversion = \"0.1\"\n", "[dependencies]\n\"hrs_std\" = \"0.1\"\n", "[dependencies]\nhrs_std.version = \"0.1\"\n"] {
        let (text, said) = driver::add_dependency(present, "hrs_std").unwrap();
        assert_eq!(text, present, "{present}");
        assert!(said.contains("already"), "{said}");
    }
    let before = "# my project's Harsh crates\n[package]\ncargo = \"Cargo.toml\" # beside it\n\n[dependencies]\n# none yet\n";
    let (after, _) = driver::add_dependency(before, "hrs_std").unwrap();
    assert!(after.starts_with("# my project's Harsh crates\n[package]\ncargo = \"Cargo.toml\" # beside it\n"), "{after}");
    assert!(after.contains("# none yet"), "{after}");
    assert!(after.contains("hrs_std = \""), "{after}");
}

/// A workspace written with a dotted key at the top level, and members
/// listed with comments between them.
#[test]
fn a_workspace_in_any_toml_form() {
    let s = Scratch::new("ws");
    for m in ["a", "b"] {
        fs::create_dir_all(s.0.join(m)).unwrap();
        fs::write(s.0.join(m).join("Cargo.toml"), format!("[package]\nname = \"{m}\"\nversion = \"0.1.0\"\n")).unwrap();
    }
    for root in ["workspace.members = [\"a\", \"b\"]\n", "[workspace]\nmembers = [\n    \"a\", # the first\n    \"b\",\n]\n"] {
        fs::write(s.0.join("Cargo.toml"), root).unwrap();
        let members = driver::workspace_members(&s.0).unwrap_or_else(|| panic!("{root}"));
        assert_eq!(members, [s.0.join("a"), s.0.join("b")], "{root}");
    }
}

/// `hrs_std` named in `Cargo.toml` by a table of its own is still found
/// (it belongs in `Hrs.toml`), and `hrs migrate` moves the whole table.
#[test]
fn a_harsh_crate_in_cargo_toml_in_any_form() {
    let cargo = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies.hrs_std]\nversion = \"0.1\"\n\n[dependencies]\nserde = \"1\"\n";
    assert_eq!(driver::harsh_crates_in_cargo(cargo), ["hrs_std"]);
    let (cargo_after, hrs_after, moved) = driver::migrate(cargo, None);
    assert_eq!(moved, ["hrs_std"]);
    assert!(!cargo_after.contains("hrs_std"), "{cargo_after}");
    assert!(cargo_after.contains("serde = \"1\""), "{cargo_after}");
    assert!(hrs_after.contains("hrs_std"), "{hrs_after}");
}

/// A member's `workspace = true` resolved from a workspace whose
/// dependency is a table of its own.
#[test]
fn a_workspace_dependency_in_a_table_of_its_own() {
    let s = Scratch::new("inherit");
    fs::write(s.0.join("Cargo.toml"), "[workspace]\nmembers = [\"app\"]\n\n[workspace.package]\nversion = \"2.0.0\"\n\n[workspace.dependencies.serde]\nversion = \"1\"\ndefault-features = false\n").unwrap();
    fs::create_dir_all(s.0.join("app")).unwrap();
    let member = "[package]\nname = \"app\"\nversion.workspace = true\n\n[dependencies]\nserde = { workspace = true, features = [\"derive\"] }\n";
    let out = driver::resolve_workspace(member, &s.0.join("app"));
    let doc: toml_edit::DocumentMut = out.parse().unwrap_or_else(|e| panic!("{e}\n{out}"));
    assert_eq!(doc["package"]["version"].as_str(), Some("2.0.0"), "{out}");
    let serde = &doc["dependencies"]["serde"];
    assert_eq!(serde.get("version").and_then(|v| v.as_str()), Some("1"), "{out}");
    assert_eq!(serde.get("default-features").and_then(|v| v.as_bool()), Some(false), "{out}");
    assert!(serde.get("features").is_some(), "{out}");
    assert!(serde.get("workspace").is_none(), "{out}");
}

/// The version this `hrs` ships of a distribution crate, from its embedded
/// manifest.
fn shipped(c: &str) -> String {
    harsh_lang::dist::FILES
        .iter()
        .find(|(p, _)| *p == format!("{c}/Cargo.toml"))
        .and_then(|(_, t)| t.lines().find_map(|l| Some(l.strip_prefix("version = \"")?.split('"').next()?.to_string())))
        .unwrap()
}

/// A project using `v~`, with `hrs_std` asked for as `req` in `Hrs.toml`.
fn std_project(s: &Scratch, req: &str) -> driver::Project {
    fs::create_dir_all(s.0.join("src")).unwrap();
    fs::write(s.0.join("Cargo.toml"), "[package]\nname = \"vec\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    fs::write(s.0.join("Hrs.toml"), format!("[dependencies]\nhrs_std = {req}\n")).unwrap();
    fs::write(s.0.join("src/main.hrs"), "fn main$:\n    let v = v~ [1.0, 2.0]\n    println! \"{}\" v\n").unwrap();
    driver::Project { root: s.0.clone() }
}

/// `hrs_std` is folded into the crate, so cargo never sees its requirement:
/// 1.0.0-rc.2 built `hrs_std = "=99.0.0"` with the 0.1.x it ships (ChatGPT's
/// review). The requirement is checked against the shipped version first.
#[test]
fn hrs_std_requirement_is_checked_before_folding() {
    let v = shipped("hrs_std");
    let s = Scratch::new("std_exact");
    let err = std_project(&s, "\"=99.0.0\"").prepare(&mut Vec::new()).unwrap_err();
    assert!(err.contains("=99.0.0") && err.contains(&v), "{err}");
    for ok in ["\"0.1\"", "\">=0.1, <0.2\"", "\"*\"", &format!("{{ version = \"={v}\" }}")] {
        let s = Scratch::new("std_ok");
        std_project(&s, ok).prepare(&mut Vec::new()).unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
}

/// The distribution check read manifest lines with an approximation of
/// Cargo's rules: `hrs_quote = "*"` was refused, and a key of that name in
/// unrelated metadata was taken for a dependency (ChatGPT's review of
/// 1.0.0-rc.2). It reads the dependency tables, with Cargo's requirements.
#[test]
fn distribution_versions_follow_cargo() {
    let v = shipped("hrs_quote");
    let check = |deps: &str| {
        let s = Scratch::new("dist");
        let m = s.0.join("Cargo.toml");
        fs::write(&m, format!("[package]\nname = \"d\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{deps}")).unwrap();
        driver::distribution(&s.0, &[m])
    };
    for ok in ["*", "0.1", ">=0.1, <0.2", &format!("={v}"), "~0.1"] {
        check(&format!("[dependencies]\nhrs_quote = \"{ok}\"\n")).unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    for bad in ["=99.0.0", "0.2", ">=0.2"] {
        let e = check(&format!("[dependencies]\nhrs_quote = \"{bad}\"\n")).unwrap_err();
        assert!(e.contains(bad) && e.contains(&v), "{bad}: {e}");
    }
    // A table form is read too; a path is someone's own checkout.
    assert!(check("[dependencies.hrs_quote]\nversion = \"=99.0.0\"\n").is_err());
    check("[dependencies]\nhrs_quote = { path = \"../hrs_quote\" }\n").unwrap();
    // Unrelated metadata is no dependency.
    check("[package.metadata.sample]\nhrs_quote = \"display\"\n").unwrap();
}
