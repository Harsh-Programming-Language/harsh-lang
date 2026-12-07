// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The project commands decided 2026-10-04: `hrs new [--lib]`, `hrs new
//! --help`, `hrs publish` (checks, then stops until the registry opens).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn hrs() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hrs"))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("harsh-projcmd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn new_help_prints_usage_and_creates_nothing() {
    let d = scratch("help");
    let out = hrs().args(["new", "--help"]).current_dir(&d).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("usage: hrs new [--lib] <name>"));
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "a project was created");
    let out = hrs().args(["new", "-x"]).current_dir(&d).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot start with `-`"));
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
}

#[test]
fn new_lib_makes_a_library_either_way_round() {
    let nested = scratch("new-path").join("examples").join("geometry");
    assert!(hrs().args(["new", "--lib"]).arg(&nested).status().unwrap().success());
    let run = hrs().arg("test").current_dir(nested).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    for (args, name) in [(["new", "--lib", "geo"], "geo"), (["new", "geo2", "--lib"], "geo2")] {
        let d = scratch(name);
        assert!(hrs().args(args).current_dir(&d).status().unwrap().success());
        let root = d.join(name);
        let cargo = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        // 0.9.0: no target paths; cargo finds `export/src/lib.rs` itself.
        assert!(!cargo.contains("path =") && !cargo.contains("[[bin]]"), "{cargo}");
        let lib = std::fs::read_to_string(root.join("src/lib.hrs")).unwrap();
        assert!(lib.contains("pub fn add") && lib.contains("#[test]"), "{lib}");
        assert!(!root.join("src/main.hrs").exists());
        assert!(root.join("Hrs.toml").exists());
    }
}

#[test]
fn publish_checks_the_package_then_stops() {
    let d = scratch("publish");
    assert!(hrs().args(["new", "--lib", "geo"]).current_dir(&d).status().unwrap().success());
    let root = d.join("geo");
    std::fs::write(root.join("Hrs.toml"), "[dependencies]\nhrs_std = \"0.1\"\nmine = { path = \"../mine\" }\n").unwrap();
    let out = hrs().arg("publish").current_dir(&root).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(err.contains("no `description`") && err.contains("no `license`"), "{err}");
    assert!(err.contains("`mine` is a path"), "{err}");
    assert!(err.contains("registry is not open yet"), "{err}");
}

/// `hrs` at a workspace's root, without a `[package]` (2026-10-13; it was
/// refused as a project with no target under `target/src/`): `check`,
/// `test` and `fmt` run in each member in `members`' order -- a `*` expanded,
/// `exclude` left out -- a Harsh member by `hrs`, a Rust member by cargo,
/// which `fmt` skips; `run` acts on one program and is refused, naming them.
#[test]
fn a_workspace_root_runs_each_member() {
    let d = scratch("workspace");
    assert!(hrs().args(["new", "app"]).current_dir(&d).status().unwrap().success());
    std::fs::create_dir_all(d.join("crates")).unwrap();
    assert!(hrs().args(["new", "--lib", "util"]).current_dir(d.join("crates")).status().unwrap().success());
    assert!(hrs().args(["new", "--lib", "old"]).current_dir(d.join("crates")).status().unwrap().success());
    let rusty = d.join("rusty");
    std::fs::create_dir_all(rusty.join("src")).unwrap();
    std::fs::write(rusty.join("Cargo.toml"), "[package]\nname = \"rusty\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    std::fs::write(rusty.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    std::fs::write(
        d.join("Cargo.toml"),
        "[workspace]\nmembers = [\n    \"app\",\n    \"crates/*\",\n    \"rusty\",\n]\nexclude = [\"./crates/old/\"]  # a comment, \"#\" in a string: [workspace]\nresolver = \"2\"\n",
    )
    .unwrap();
    let members = harsh_lang::driver::workspace_members(&d).unwrap();
    let names: Vec<_> = members.iter().map(|m| m.strip_prefix(&d).unwrap().display().to_string()).collect();
    assert_eq!(names, ["app", "crates/util", "rusty"]);
    assert!(harsh_lang::driver::workspace_members(&d.join("app")).is_none());

    let out = hrs().arg("test").current_dir(&d).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let order: Vec<_> = err.lines().filter(|l| l.starts_with("hrs: workspace member")).collect();
    assert_eq!(order, ["hrs: workspace member app", "hrs: workspace member crates/util", "hrs: workspace member rusty (Rust, by cargo)"], "{err}");
    assert!(!d.join("crates/old/export").exists() && !d.join("export/crates/old").exists(), "an excluded member was built");
    // 0.9.0, the user's option A (2026-10-14): one `export/` at the root is
    // the Rust workspace -- each Harsh member transpiled at its place, the
    // Rust member mirrored, one `target/` -- and `hrs`'s files in `.hrs/`.
    let ex = d.join("export");
    assert!(ex.join("Cargo.toml").is_file() && ex.join("target").is_dir());
    assert!(ex.join("app/src/main.rs").is_file() && ex.join("crates/util/src/lib.rs").is_file());
    assert!(ex.join("rusty/src/lib.rs").is_file() && !ex.join("crates/old").exists());
    assert!(!d.join("app/export").exists() && !d.join("app/target").exists());
    assert!(d.join(".hrs/members/app/maps/main.map.json").is_file());
    let out = hrs().args(["-c", "build", "--quiet"]).current_dir(&d).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let out = hrs().args(["fmt", "--check"]).current_dir(&d).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && !err.contains("rusty"), "{err}");

    let out = hrs().arg("run").current_dir(&d).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("run it in a member's folder (app, crates/util, rusty)"), "{err}");
}

/// A flag without its value, an extra name, or a leaf cargo refuses as a
/// package name exits 2 and writes nothing (ChatGPT's review of 1.0.0-rc.2:
/// all of these exited 0). A space is fine in a parent directory.
#[test]
fn command_lines_cargo_would_refuse_exit_2_and_write_nothing() {
    let d = scratch("refuse");
    std::fs::write(d.join("a.hrs"), "fn main$:\n    println! \"hi\"\n").unwrap();
    std::fs::write(d.join("s.rs"), "fn main() {}\n").unwrap();
    let code = |c: &mut Command| c.current_dir(&d).output().unwrap();
    for args in [&["a.hrs", "-o"][..], &["a.hrs", "--map"], &["a.hrs", "-o", "--check"]] {
        let out = code(hrs().args(args));
        assert_eq!(out.status.code(), Some(2), "hrs {args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("needs a path"), "hrs {args:?}");
    }
    let out = code(Command::new(env!("CARGO_BIN_EXE_hrs-from")).args(["s.rs", "-o"]));
    assert_eq!(out.status.code(), Some(2));
    let out = code(hrs().args(["new", "one", "two"]));
    assert_eq!(out.status.code(), Some(2));
    assert!(!d.join("one").exists() && !d.join("two").exists());
    for bad in ["my app", "1st", "fn", "a.b"] {
        let out = code(hrs().args(["new", bad]));
        assert_eq!(out.status.code(), Some(2), "hrs new {bad:?}");
        assert!(!d.join(bad).exists(), "hrs new {bad:?} wrote a directory");
    }
    let spaced = d.join("my projects").join("tally");
    assert!(code(hrs().arg("new").arg(&spaced)).status.success());
    assert!(std::fs::read_to_string(spaced.join("Cargo.toml")).unwrap().contains("name = \"tally\""));
}

/// `hrs new` refuses what `cargo new` refuses and warns where it warns, in
/// its words (ChatGPT's review of 1.0.0-rc.3: `deps` and an absolute
/// `/…/-foo` were made and then failed to build, `café` was refused though
/// Cargo builds it). Each answer below is `cargo new`'s, checked with cargo
/// 1.97 on 7 December 2026.
#[test]
fn new_names_follow_cargo_new() {
    let d = scratch("cargo-names");
    let new = |args: &[&str]| hrs().arg("new").args(args).current_dir(&d).output().unwrap();
    let abs_dash = d.join("-foo");
    for (args, said) in [
        (vec!["deps"], "conflicts with cargo's build directory names"),
        (vec!["build"], "conflicts with cargo's build directory names"),
        (vec!["examples"], "conflicts with cargo's build directory names"),
        (vec!["incremental"], "conflicts with cargo's build directory names"),
        (vec!["test"], "conflicts with Rust's built-in test library"),
        (vec!["--lib", "test"], "conflicts with Rust's built-in test library"),
        (vec!["try"], "it is a Rust keyword"),
        (vec!["Self"], "it is a Rust keyword"),
        (vec!["1st"], "the name cannot start with a digit"),
        (vec!["a.b"], "characters must be Unicode XID characters"),
        (vec![abs_dash.to_str().unwrap()], "the first character must be a Unicode XID start character"),
    ] {
        let out = new(&args);
        assert_eq!(out.status.code(), Some(2), "hrs new {args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains(said), "hrs new {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(!d.join(args.last().unwrap()).exists(), "hrs new {args:?} made a folder");
    }
    for (args, warned) in [
        (vec!["café"], Some("contains non-ASCII characters")),
        (vec!["std"], Some("may be confused with the package with that name in Rust's standard library")),
        (vec!["--lib", "deps"], Some("will not support binary executables with that name")),
        (vec!["gen"], None),
        (vec!["my-app"], None),
        (vec!["_x"], None),
    ] {
        let out = new(&args);
        assert!(out.status.success(), "hrs new {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        let err = String::from_utf8_lossy(&out.stderr);
        match warned {
            Some(w) => assert!(err.contains("warning") && err.contains(w), "hrs new {args:?}: {err}"),
            None => assert!(!err.contains("warning"), "hrs new {args:?}: {err}"),
        }
        let name = args.last().unwrap();
        assert!(fs::read_to_string(d.join(name).join("Cargo.toml")).unwrap().contains(&format!("name = \"{name}\"")));
    }
}
