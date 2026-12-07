//! The README is checked like the guide (0.12.1). It had said for months that
//! the transpiler "understands block structure and nothing else" and that
//! juxtaposed calls were deferred, long after both were untrue (found by
//! ChatGPT's review of 0.12.0). Prose can't be tested, so its Status section
//! names the minor version it describes, and fails here at the next minor
//! release until someone has reread it; and every Harsh block in it must
//! transpile.

use std::path::Path;

fn readme() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md")).unwrap()
}

#[test]
fn the_status_section_describes_this_minor_version() {
    let v = env!("CARGO_PKG_VERSION");
    let minor: String = v.split('.').take(2).collect::<Vec<_>>().join(".");
    let r = readme();
    let status = &r[r.find("## Status").expect("a Status section")..];
    let status = &status[..status[3..].find("\n## ").map_or(status.len(), |e| e + 3)];
    assert!(
        status.contains(&format!("describes Harsh {minor},")),
        "README's Status describes another version than {minor}: reread it, then name {minor} in it"
    );
}

#[test]
fn every_harsh_block_transpiles() {
    let r = readme();
    let mut n = 0;
    let mut rest = r.as_str();
    while let Some(at) = rest.find("```rust harsh\n") {
        let body = &rest[at + 14..];
        let end = body.find("\n```").expect("a closed fence");
        let block = &body[..end];
        let src = format!("fn main$:\n{}\n", block.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n"));
        if let Err(e) = harsh_lang::driver::transpile_str(&src) {
            panic!("README block does not transpile: {e}\n{block}");
        }
        n += 1;
        rest = &body[end..];
    }
    assert!(n >= 3, "only {n} Harsh blocks found");
}
