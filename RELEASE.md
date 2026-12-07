# Releasing Harsh — every product, in order

One file for the whole release: what to check, what to publish and where, in
the order that works, then how anyone installs each product. It is kept at
the root of the project and updated with every delivery; the version numbers
below are this release's.

**Nothing is published until you decide to.** A version is spent the moment
it is uploaded anywhere: a fix afterwards gets the next number.

**1.0.0-rc.4** follows 1.0.0-rc.3 (handed over, never published) with the
fixes from ChatGPT's review of it (`CHANGELOG.md`).

**Verified for this delivery (1.0.0-rc.4)**, by the release check on Linux
(its report is in the bundle): 503 tests, 0 ignored, no warnings; fuzzing,
64 mutations of every corpus file, no crash; `check.sh`, the self-hosted
output identical; the corpus (545 files) against 1.0.0-rc.3, identical; the
round trip, 541 converted, and rustc type-checking 449 returned programs in
a tree of returned files, the garden control failing as it must; Harshlings
0.1.11's 65 exercises, 0 problems, and `hrs fmt` over their solutions; the
four books' 402 programs built and run; the public tree's sources and tests
the development tree's; the developer book's quotes current. ChatGPT's
acceptance script for rc.3: 15 of 15 (12 fail on rc.3). The version and
package-name rules were checked against `cargo check` and `cargo new`. Not run here: Miri over
`hrs_std`, and a build with the minimum Rust, 1.85 -- both for your Mac
(`MAC-CHECKLIST-1.0.0-rc.4.md`).

**Before publishing: the independent review** (the rule since 0.13, agreed
2026-12-05). The bundle goes to ChatGPT alone, without the work behind it.
Each finding is reproduced before anything changes, fixed with a test that
fails on the wrong answer, and the bundle rebuilt and sent again. Publish
only a bundle whose review found nothing; a finding after that goes into
the next release.

## Version numbers

Harsh is public -- its website, the Book, crates.io -- so its numbers keep
Cargo's promise for versions below 1.0 (the user's rule, 2026-09-30):

- **A breaking change bumps the middle number**, `0.2.0` → `0.3.0`: anything
  that makes code the previous release accepted refused, or changes what it
  means. A dependency on `"0.2"` never receives it unasked.
- **Everything else bumps the last number**: fixes, additions, books.
- A number is never reused once pushed or published; one built but never
  pushed may be renumbered (0.1.56 became 0.2.0).

## Where the files are

In the delivery bundle, this file sits in `_Installation & Deployment/` with
`TESTING.md` (what is new, and how to try it) and `DEPLOY-WEBSITE.md` (a copy
of `site/DEPLOY.md`). Beside that folder: `harsh-public-1.0.0-rc.4.tar.gz` (the public tree: the
crate, the kernel's sources in `kernel/`, the website in `site/`),
`harshlings-0.1.11.tar.gz`, `editors/` (the VS Code `.vsix`, the Zed
repositories), `jupyter/` (the kernel's wheel). Everything else is in the
public tree: what is new in `CHANGELOG.md`; the website's full guide in
`site/DEPLOY.md`; the Jupyter kernel's in `docs/JUPYTER.md`.

## The products

| Product | Version | Where it is published | From |
|---|---|---|---|
| `harsh-lang` -- `hrs`, `hrs-from`, `hrs-remap`, `hrs-lsp` | **1.0.0-rc.4** | crates.io | this repository |
| Harsh's standard distribution -- `hrs_std` 0.1.6, `hrs_proc_macro` 0.2.11, `hrs_quote` 0.1.1, `hrs_syn` 0.1.1 | inside `hrs` | nowhere: shipped inside `harsh-lang` | this repository |
| The Jupyter kernel, `harsh-kernel` | **0.1.3** | PyPI | `kernel/` |
| The VS Code extension, `harsh-lang.harsh-lang` | **0.1.6** | the VS Code Marketplace (Open VSX: not yet) | `editors/vscode-harsh/`; the `.vsix` in the bundle |
| Harshlings, the exercises | **0.1.11** | its own GitLab repository | the bundle's `harshlings-0.1.11.tar.gz` |
| The website, **https://harsh-lang.com/** | -- | GitHub Pages, from the GitHub mirror | `site/` |
| The Zed extension and its tree-sitter grammar | 0.1.0 | not yet: the Zed registry, when ready | `editors/zed-harsh/`, `editors/tree-sitter-harsh/` |
| The Rouge lexer (GitLab's colours) | -- | a pull request to `rouge-ruby/rouge` | `editors/rouge-harsh/` |

**1.0.0-rc.4 is breaking** against the published 0.9 (0.10.0 to 0.14.2 were
handed over, never published, so their changes come with this one; 0.14.0
refuses a unary minus written apart from its operand, `x + - y`,
and `<<-`, now reserved; it needs Rust 1.85). Forms 0.9 read that are
refused: an `else` that does not stand under its `if`; a literal inside an
array or a tuple that is not isolated; a line indented under a bare `return`
or `break`; a tight operator whose operand holds a space, `0..n - 1`,
`take 0..3`, `fun x+1`, `f a<b`; an operator spaced on one side only,
`x+ 1`; a unary minus apart from its operand, `x + - y`, `(- 1)` (write
`-y`, `(-1)`); and `<<-` in any spacing (write `x << -1`). New, not breaking: operator sections, `||+ 1||`, and function composition, `f <<| g`. Changes of meaning: `a -b` is now the
call `a(-b)` (it was a subtraction), and a range is never an atom, so
`take 0..3`, which 0.9 read as `take(0..3)`, is refused -- write
`take (0..3)`. The `else` placement is layout: run `hrs fmt` once in each
project (`hrs fmt --diff` shows the changes first) -- ShopBill, BenView,
vidl, CarLab; the website and the books are done in this tree. The others
are yours to write, and `hrs` names each place. `hrs fmt` no longer adds or
removes parentheses. The Rust in `export/src` is laid out by rustfmt when it
is installed. A project made for 0.9.0 needs no `hrs migrate`. Harshlings
0.1.11 changes two hints for 0.12.0; its exercises run unchanged.

The home repository is GitLab,
`https://gitlab.com/bahiminin.benoit.dah.opensource/harsh-lang`; GitHub,
`https://github.com/Harsh-Programming-Language/harsh-lang`, is its mirror,
fed by GitLab, and the only place the website is built.

## Part 1 — Publishing

### 0. Once: accounts and tokens

Turn on two-factor authentication everywhere first. Tokens stay in each
tool's own login, never in the repository.

| Account | Token | Used by |
|---|---|---|
| GitLab | your usual login | `git push` |
| GitHub | the mirror's **fine-grained** token, scoped to `harsh-lang`: *Contents: read and write* **and** *Workflows: read and write* | GitLab's push mirror (GitLab: Settings → Repository → Mirroring repositories) |
| crates.io | an API token: `cargo login` | step 3 |
| PyPI | an API token (the first upload needs scope *Entire account*; afterwards, one scoped to `harsh-kernel`) | step 4 |
| Azure DevOps (Marketplace) | a Personal Access Token, scope *Marketplace: Manage*, for publisher `harsh-lang`: `npx @vscode/vsce login harsh-lang` | step 5 |
| Eclipse (Open VSX) | an access token | step 6, later |

On GitHub, once: repository → Settings → Pages → *Build and deployment* →
Source: **GitHub Actions** (step 8).

### 1. Check on your Mac

From a fresh copy of the public tree:

```sh
mkdir -p ~/harsh-release && cd ~/harsh-release
tar -xzf /path/to/bundle/harsh-public-1.0.0-rc.4.tar.gz       # makes harsh/
cd harsh
cargo test --locked                                 # expect 495 passed, 0 ignored
./check.sh                                          # the examples, the self-host, the site's gates (the editor's needs node)
```

**Miri over `hrs_std`**, which ships inside `harsh-lang`:

```sh
cd hrs_std
cargo test                                                   # 1. all pass
MIRIFLAGS=-Zmiri-tree-borrows cargo +nightly miri test       # 2. all pass: Tree Borrows
cargo +nightly miri test                                     # 3. all pass: Stacked Borrows
```

Record all three results, views included. Since 0.1.37 a view is a value holding a
reference to its matrix, and `hrs_std` has no `unsafe` code at all -- since
0.6.4 the compiler forbids it (`#![forbid(unsafe_code)]`). A failure here is a
real bug, in `hrs_std` or in a dependency.

```sh
sed -i '' 's/^nalgebra = "0.33"/nalgebra = "0.35"/' Cargo.toml
cargo test                                          # 25 passed, as with 0.33
sed -i '' 's/^nalgebra = "0.35"/nalgebra = "0.33"/' Cargo.toml
cd ..
```

If it fails, the Playground's matrices wait for a fix; nothing else does.

**The minimum Rust, 1.85** (since 0.14; the release check cannot run it in
Claude's container):

```sh
rustup toolchain install 1.85
cargo +1.85 build --release --locked                         # builds, no error
cargo +1.85 test --release --locked                 # expect 495 passed
```

A failure names what needs a newer Rust: either that code changes, or the
manifests' `rust-version` rises with a note in `CHANGELOG.md`.

### 1b. Try it on your Mac, before publishing anything

From the same `harsh/` folder, your own build first:

```sh
cargo install --path . --locked --force                      # hrs and its tools, from this tree
hrs --version                                       # 1.0.0-rc.4
```

**The website, locally:**

```sh
cargo install dioxus-cli@0.7 --locked               # once (or: cargo binstall dioxus-cli@0.7)
rustup target add wasm32-unknown-unknown            # once
cd site && hrs -- dx serve                          # writes site/export/, the Rust project, and runs dx there
                                                    # `dx` must be Dioxus's: `hrs which dx` lists every `dx` on PATH (Deno installs one too)
```

Open **http://127.0.0.1:8080/**. Then:

- **Learn** → the Book, *By Example*, the guide (served from `site/public/`);
- **Converter**: type Harsh, read the Rust; **Format**; the sample chips;
  then **Rust → Harsh** (the Rust on the right becomes the input, its Harsh on
  the right), and back with **Harsh → Rust**;
- **Playground**: Run the word count (`the: 3`, `and: 2`, `cat: 1`); then
  `let vector = v~ [1,3,4]` / `println! "{}" vector` -- the matrix check,
  against the Rust Playground's nalgebra;
- **the editor**, in both pages: Enter after `fn main$:`, after `let x =`,
  after a continued line; Tab and Shift-Tab through the legal columns; `(`,
  `[`, `{`, `"` closing themselves, a closer stepped over, Backspace in
  `()`, Enter between brackets; Tab never leaves the editor (Escape, then
  Tab, does); Ctrl-Z undoes each.

**The Jupyter kernel, from the bundle's wheel.** `python -m …` for every
command, so pip, the kernel and Jupyter are the same Python (on a Mac,
`python3` can be Xcode's while `pip` is conda's); `--no-deps`, so the
reinstall touches only Harsh's kernel, not Jupyter's own packages; and from
outside the repository (`cd ~`), so Python finds the installed kernel, not
the tree's `kernel/` folder:

```sh
cd ~
python -m pip install --force-reinstall --no-deps /path/to/bundle/jupyter/harsh_kernel-0.1.3-py3-none-any.whl
python -m harsh_kernel.install                      # needs evcxr_jupyter, installed once
python -m jupyter kernelspec list                   # lists harsh (and rust, from evcxr)
python -m jupyter lab                               # the "Harsh" kernel: a cell with a type error
                                                    # reports it at the cell's own line
```

Matrices work in the notebook: a cell with `let v = v~ [1, 3, 4]` then `v`
prints the vector. The first such cell says `hrs_std` was added, and takes a
minute or two while evcxr compiles nalgebra; later ones are quick.

**The VS Code extension:**
`code --install-extension /path/to/bundle/editors/harsh-lang-0.1.6.vsix`.

What is new, with commands to try each: `TESTING.md`, next to this file.

### 2. GitLab — the home repository (and, through it, GitHub)

The mirror's token must have *Workflows* (step 0) **before** this push: it
carries `.github/workflows/pages.yml`, which GitHub refuses otherwise.

```sh
cd harsh-lang                                       # your clone of the GitLab home
tar -xzf /path/to/bundle/harsh-public-1.0.0-rc.4.tar.gz --strip-components=1
test ! -d harsh && grep '^version' Cargo.toml       # version = "1.0.0-rc.4", and no harsh/ folder
V=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2 | cut -d+ -f1)
echo "$V"                                           # 1.0.0-rc.4 -- the tag and message below use it
git status
git add -A
git commit -m "$V: Rust's precedence, spacing agrees with it, operator sections"
git tag -a "v$V" -m "$V"
git push origin main "v$V"                          # if it times out: push main, then the tag
```

**If 0.7.3 to 0.7.6 were not pushed:** this commit carries it too -- nothing is
rewritten; `git status` shows the whole difference from what GitLab has.

The tag and the message's number come from `Cargo.toml` itself, so they
cannot name another release (0.7.0's sheet had kept 0.6.4's commands, with
the tag `v0.2.1`, and they were pasted -- 2026-10-06).

Then check GitLab's pipeline is green, and the GitHub mirror has the commit
(GitLab: Settings → Repository → Mirroring repositories shows the last sync
and any error).

### 3. crates.io — `harsh-lang`, and only it

**Once, when convenient: reserve the four distribution names on crates.io.**
`hrs_std`, `hrs_proc_macro`, `hrs_quote` and `hrs_syn` are served from
inside `hrs` and not published; a stranger's crate of the same name would be
what `cargo add hrs_std`, typed by mistake, fetches. A placeholder crate under
each name, pointing to `hrs add` in its README, closes that door (agreed
2026-09-29; `hrs add` is for Harsh's crates, `cargo add` for Rust's).


From the same clone:

```sh
cargo publish --dry-run
cargo publish
```

The four crates of the standard distribution are **not** published: they
travel inside `harsh-lang`, and `hrs` serves them.

### 4. PyPI — the Jupyter kernel, `harsh-kernel`

After step 3 (the kernel runs `hrs`, which users install from crates.io):

```sh
cd kernel
python -m pip install --upgrade build twine
rm -rf dist *.egg-info
python -m build                                     # dist/harsh_kernel-0.1.3-py3-none-any.whl and .tar.gz
python -m twine upload dist/*                       # paste the PyPI token at the prompt
rm -rf dist *.egg-info build
cd ..
```

A 403 *"not allowed to upload"* means the name `harsh-kernel` is taken on
PyPI: stop, and choose another name. Warnings about PATH, OpenSSL or
*trusted publishing* are harmless.

### 5. The VS Code Marketplace — the extension

First, what the Marketplace has:

```sh
npx @vscode/vsce show harsh-lang.harsh-lang | grep -i version
```

If it shows **0.1.6**, nothing to do. If it shows an older version:

```sh
npx @vscode/vsce publish --packagePath /path/to/bundle/editors/harsh-lang-0.1.6.vsix
```

### 6. Open VSX — not yet published

For VSCodium, Cursor and other editors built on VS Code. When you decide,
once: `npx ovsx create-namespace harsh-lang -p <token>`; then each version:

```sh
npx ovsx publish /path/to/bundle/editors/harsh-lang-0.1.6.vsix -p <token>
```

### 7. Harshlings

After step 3 (Harshlings' CI installs `harsh-lang` from crates.io). Harshlings
0.1.11 changes two hints (`ownership02`, `rc01`: a reference argument may be
bare, `length &s`):

```sh
cd harshlings                                       # your clone
git rm -r -q exercises solutions                    # a tarball adds, it never deletes
tar -xzf /path/to/bundle/harshlings-0.1.11.tar.gz --strip-components=1
test ! -d harshlings
python3 verify.py                                   # 65 exercises, 0 problems
git add -A
git commit -m "0.1.11: hints for Harsh 0.12.0, a bare reference argument"
git push origin main
```

### 8. The website

Nothing to run: GitHub builds it -- every page pre-rendered as HTML -- and deploys it from the push of step 2, once
Pages' source is *GitHub Actions* (step 0). Then GitHub → Actions →
*Publish the site* is green, and the site is at
**https://harsh-lang.com/**.

Everything else -- committing `site/Cargo.lock`, the checks after a deploy,
what to do when a step fails, and how the domain is set up -- is in
**`site/DEPLOY.md`** in the public tree.

### 9. Zed — not yet published

The extension and its grammar go to the Zed registry as their own GitHub
repositories, when the two known Enter issues are settled. When you decide:

1. From the bundle's `editors/harsh-zed-repos.tar.gz`: push
   `tree-sitter-harsh` to GitHub, note its commit SHA, set it as `rev` in
   `zed-harsh/extension.toml`, push `zed-harsh`.
2. In Zed, *zed: install dev extension* on `zed-harsh` (after
   `rustup target add wasm32-wasip1`) -- its first real build.
3. Fork `zed-industries/extensions`; `git submodule add
   https://github.com/Harsh-Programming-Language/zed-harsh.git
   extensions/harsh`; append `extensions-entry.toml` to `extensions.toml`;
   `pnpm sort-extensions`; open the pull request.

### 9b. Rouge — Harsh's colours on GitLab

GitLab colours code with Rouge. `editors/rouge-harsh/` holds a Harsh lexer
with its spec, demo and visual sample, checked against Rouge's own suite. When
you decide:

1. Fork `rouge-ruby/rouge`; copy the four files to the same paths; add
   ``- Harsh (`harsh`)`` to `docs/Languages.md`, in alphabetical order.
2. `bundle exec rake` in the fork.
3. Open the pull request, "Add Harsh lexer", linking https://harsh-lang.com/.

Once Rouge releases it and GitLab takes that release, a fence can say
`harsh`. GitHub's Linguist waits on usage: `editors/linguist/README.md`.

### 10. Check it all landed

- `cargo info harsh-lang@1.0.0-rc.4` shows the candidate after publication
- GitLab: the `v1.0.0-rc.4` tag, a green pipeline; GitHub: the same commit
- GitHub → Actions: *Publish the site* green; the site passes the checks of step 8
- `pip index versions harsh-kernel` shows 0.1.3
- the Marketplace shows the extension at 0.1.6
- Harshlings' pipeline is green against the `harsh-lang` just published

### What comes next

Not in this release, and waiting on your ruling (the roadmap has each, at its
top): `take (1)..(split n) 2`; `a[i, j]` beside `a[(i, j)]`; `&a[range, range]`
as a matrix view.

## Part 2 — Installing

What anyone does, once the products are published.

**Harsh itself** (needs Rust, from `https://rustup.rs`):

```sh
cargo install harsh-lang@1.0.0-rc.4 --locked   # hrs, hrs-from, hrs-remap, hrs-lsp
hrs --version                     # 1.0.0-rc.4
hrs new hello && cd hello && hrs run
```

**Hover, go-to-definition and completion** in any editor need rust-analyzer,
once: `rustup component add rust-analyzer` -- or VS Code's rust-analyzer
extension, whose copy is used. Without either, everything else works, and the
editor says so once. `HRS_LSP_LOG=/some/file` makes `hrs-lsp` log what it asked
and what came back.

**VS Code:** search *Harsh* in the Extensions view, or
`code --install-extension harsh-lang.harsh-lang` (from a file:
`code --install-extension editors/harsh-lang-0.1.6.vsix` from the bundle). It finds `hrs-lsp` on the
PATH for formatting, indentation and diagnostics.

**Jupyter:**

```sh
cargo install evcxr_jupyter && evcxr_jupyter --install   # Rust's kernel, which runs the code
cd ~
python -m pip install harsh-kernel                       # or --no-deps with the bundle's wheel, as in step 1b
python -m harsh_kernel.install                           # registers "Harsh"
```

Then pick the **Harsh** kernel. More in `docs/JUPYTER.md`.

**Harshlings:**

```sh
git clone https://gitlab.com/bahiminin.benoit.dah.opensource/harshlings
cd harshlings && hrs run
```

**The website:** nothing to install -- **https://harsh-lang.com/**. To run it
locally: `cargo install dioxus-cli@0.7 --locked`, `rustup target add
wasm32-unknown-unknown`, then in `site/`: `hrs -- dx serve` (which writes
`site/export/` and runs `dx` there), and open
`http://127.0.0.1:8080/`.

**Zed** (until it is in the registry): *zed: install dev extension* on
`zed-harsh` from the bundle's `editors/harsh-zed-repos.tar.gz`.
