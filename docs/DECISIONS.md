# Harsh — settled decisions

The language decisions behind Harsh, each with its reason and its edge cases.
They are settled: a question answered here is not reopened. When something in
Harsh surprises you, look here first; when hand-written Harsh fails, suspect
the writing before the transpiler — check it against these rules, the guide
and the changelog.

Every Harsh example below transpiles with the current `hrs`.

## How Harsh maps to Rust

Harsh is a mapping of Rust's syntax, never a guess about it. Each Rust form
has one Harsh spelling; `hrs` translates token for token where the two
languages agree, and rustc judges the result. Harsh refuses a form only when
it can know, without types, that the form is wrong.

## Paths and generics: `.` is `::`, `.<` is `::<`

Rust's `::` is Harsh's `.` everywhere, the turbofish included. Rust's `<` is
Harsh's `<`. Nothing is inserted and nothing is guessed (decided 2026-10-03
and 2026-10-04; built in 0.4.0 and 0.5.0).

```rust harsh
let v = Vec.<u32>.new$                    // Vec::<u32>::new()
let n = std.mem.size_of.<u64>$            // std::mem::size_of::<u64>()
let x = "42" <- parse.<i32>$ <- unwrap$   // "42".parse::<i32>().unwrap()
let s = v <- iter$ <- sum.<u32>$          // v.iter().sum::<u32>()
```

A `<` opens a generic list in exactly these places, and is a comparison
everywhere else:

| Place | Example |
| --- | --- |
| A definition's header | `fn first<T> (v: &[T]) -> &T:`, `struct Pair<T>` |
| A type, after an annotation's `:` | `let v: Vec<Vec<u8>> = Vec.new$` |
| A type, after `->` | `fn f$ -> Option<u8>:` |
| A type, after `as` | `x as usize` |
| `impl … for` and `where` bounds | `impl From<u8> for Celsius` |
| After a `.` — the turbofish | `Vec.<u32>.new$` |
| Opening a qualified path | `<Celsius as Default>.default$` |

A type position runs up to the next boundary: `=`, `)`, `,`, `|`, `]` or
the block opener. A comparison cannot cross a boundary to borrow a `>`.

Edge cases:

- **`Vec<u32>.new$`** — the dot is missing. It is mapped as written, Rust's
  `Vec<u32>::new()`, and rustc rejects it. Write `Vec.<u32>.new$`.
- **`>>` in a type** closes two lists: `let v: Vec<Vec<u8>> = Vec.new$`. In an
  expression it is a shift: `let half = n >> 1`.
- **`x as usize < y`** — after `as` comes a type, so Rust reads `usize<y` as
  the start of a generic list and rejects the line. Harsh agrees with Rust:
  write `(x as usize) < y`.
- **A comparison beside a turbofish** — `v <- len$ < size_of.<u64>$` holds
  both, and each is read by its own rule.

## The arrow `<-`: a space on each side, a name after it

*Superseded in part on 2026-12-02 (0.12.0): `<-` is spaced on both sides or tight on both, below.*

`<-` reaches into a value: a field or a method. It is Rust's `.` (decided
2026-10-04; built in 0.5.0 and 0.5.1).

```rust harsh
let n = words <- len$                     // words.len()
let first = pair.0                        // a tuple's item: a dot, not `<-`
let low = n < -1                          // a comparison with a negative
```

Two rules, both refused when broken:

1. **A space on each side:** `value <- method`. Written tight, `x<-y` reads as
   the comparison `x < -y` misspelt — and it compiled silently as the field
   `x.y` when `x` had a field `y` of the comparison's type.
2. **A name after it:** a field or a method, never a number, a negative or a
   bracket. A tuple's item is `t.0`, with a dot.

| Written | Read as |
| --- | --- |
| `x<3`, `x < 3` | a comparison |
| `x< -3`, `x < -3` | a comparison with a negative |
| `x <- len$` | a method |
| `x<-3`, `x<-y`, `x <-y`, `x<- y` | refused: no space around `<-` |
| `x <- 3`, `x <- -3`, `x <- (y)` | refused: no name after `<-` |

Rust lexes `<-` as one token too, which is why Rust itself writes `x < -3`
with a space.

## Statements and blocks

- **No `;` ends a line** (0.2.0). A block whose last value is to be discarded
  ends with a line `()`:

```rust harsh
for w in words:
    seen <- insert w
    ()
```

- **An inline block holds one expression.** Several statements on one line
  are Rust's braces, kept on purpose:

```rust harsh
let a = if c { f$; g$ } else { h$ }
let b = { let u = 3; u * u }
```

- **No mixed `if`** (2026-10-04): an inline branch takes an inline `else`,
  and a block `else` takes a block `if`. `if c: a else:` with the `else` block
  beneath is refused.

```rust harsh
let y = if n > 0: "pos" else: "neg"
let z =
    if n > 0:
        "pos"
    else:
        "neg"
```

- **`:` and `do:` both open a block.** A choice of style: `:` is compact,
  `do:` states the intent.
- **A body sits deeper than its header;** beyond that its depth is free. Under
  a signature broken over several lines, 4 or 8 both read clearly. `hrs fmt`
  has one standard layout and normalises it — an author who wants their own
  layout does not run the formatter.

## Application and isolation

Arguments are juxtaposed; parentheses isolate any argument that is not an
atom. Parentheses are Harsh's one isolation tool.

**The reason, which explains every case** (decided 2026-10-05): Harsh
separates arguments with spaces, so an argument of several tokens would read
as several arguments. Where spaces separate, a multi-token argument is
isolated; where nothing needs separating, nothing is. Taught whole in the
Book, §2.7 *One argument, one atom*.

```rust harsh
let s = add (n * 2) (-1)                  // add(n * 2, -1)
let r = show pair.0 pair.1                // a tuple's item is an atom
let q = f ({ let u = 3; u * u })          // a block passed as an argument
```

- **A tuple index applies to one atom.** To index a tuple produced by several
  tokens, isolate them: `(f src).0`, `(p <- pair$).1`. An atom needs nothing:
  `t.0`, `v[0].1`, `f$.0`. In `f src.0` the `.0` is `src`'s. As an argument,
  `show (f src).0` is `show(f(src).0)`: parentheses only group (the user's
  ruling, 2026-12-01), so `(f src).0` is one atom; the refusal of 2026-10-06
  guarded a bug that took the argument's first `(` for a group, and is
  lifted. `show ((f src).0)` stays valid. The Rust drops
  the isolation around a call, `f(src).0`, and keeps it where Rust needs it,
  `(a + b).0` (decided 2026-10-05). A tight index is the same: a call's
  result is indexed isolated, `(f src)[i]`, and the Rust is `f(src)[i]`;
  `hrs-from` writes it so (0.7.3).
- **A lone parameter may drop its parentheses**, since nothing needs
  separating: `fn double n: i32 -> i32: n * 2`. Two or more are each isolated:
  `fn add (a: i32) (b: i32) -> i32: a + b`.
- **After a constructor, a single argument needs no parentheses**:
  `Some &x`, `Some &mut x`, `Some mut line`, `Some ref x`, in patterns and
  expressions alike. A constructor is a `struct` or enum variant the files
  declare -- a variant one level under its `enum` or inline after its `\`,
  never a record variant's fields (0.7.3, Docreview's H13) -- or the prelude's `Some`, `Ok`, `Err` -- known from the
  declarations, never from a name's case (Rust does not care how a name is
  spelt). After any other name `&` is bit-and, so a reference argument is
  isolated: `f (&x)`, `read_line (&mut buf)`. *Since 2026-12-02 (0.12.0) a
  tight prefix after a space starts an argument after any name, `f &x`.* Several arguments are each
  isolated: `Rgb (mut r) g b` (decided 2026-10-05).
- **A leading `-` is isolated, everywhere**: `f (-1)`, `Celsius (-40)` --
  `f -1` is subtraction, and a pattern follows the same rule (decided
  2026-10-05). *Since 2026-12-02 (0.12.0) `f -1` is `f(-1)`; subtraction is
  `f - 1` or `f-1`.*
- **A range of atoms is an atom** (*superseded 2026-12-02, 0.12.0: a range
  is never an atom, `f (0..3)`; below*): `f 0..3` is `f(0..3)`, `g 0..=n`. Ends
  that are not atoms leave `..` an operator: `f (a + 1..n)`,
  `Celsius (-40..=0)`. Spacing never matters, so `f ..n` is the range from
  `f` to `n`; a range with no start, as an argument, is isolated: `h (..n)`
  (decided 2026-10-05; it changed `f 0..3` from `f(0)..3`).
- **Commas separate as spaces do**: a literal inside a tuple is isolated,
  `(1, (P\ x = 1, y = 2))`, or its fields would read as the tuple's items.
- **A block passed as an argument is isolated**, `f ({ … })`. Braces right
  after a name, `f { … }`, are refused: Rust reads them as a struct literal.
  An empty record keeps its braces, `Empty {}`.

## Struct literals: `P\` only

```rust harsh
let p = Point\ x = 1.0, y = 2.0          // inline
let q =
    Point\
        x = 1.0
        y = 2.0                            // one field per line
let r = Line\ from = (Point\ x = 0.0, y = 0.0), to = q   // nested: isolated
```

A pattern takes the same mark, `P\ x, y`, with a rename keeping Rust's `:`,
`P\ x: px, ..`; nested in another pattern it is isolated like a nested
literal:

```rust harsh
let Point\ x, y = p
for (i, (Point\ x, ..)) in points <- iter$ <- enumerate$:
    println! "{i}: {x}"
let xs: Vec<f64> = points <- iter$ <- map (|(Point\ x, ..)| *x) <- collect$
```

There is one spelling for each: a braced literal and a braced pattern are both
refused (the pattern since 0.6.0 — it had been "still accepted" in some places
and refused in others, ruled 2026-10-04). An empty record keeps its braces,
`Empty {}`.

Fields take `=`, so a literal can never borrow a `>` or a `:` from around it.
A brace form `P { x = 1 }` existed early and was dropped, and considered again
on 2026-10-04 and left dropped: a second spelling, a near-twin of Rust's
`P { x: 1 }`, and a third meaning for braces. `P { x: 1 }` is refused with the
`P\` forms in the message.

A literal as an argument is isolated like any argument of several tokens,
`push (Card\ id = 1)`, inline or with its fields beneath and the `)` after
them -- after a constructor too, `Ok (View\ title = t)`: a constructor's single
argument goes bare only when it is one atom with a prefix, `Some &x`, and a
literal is not (decided 2026-10-12, ShopBill's S2). The bare form is refused
with the isolated one named (since 0.8.2); before, it became
`push(Card) { … }`, and rustc's error pointed at the generated brace.

Its layout with the fields beneath (decided 2026-10-13, built in 0.8.4): the
fields one unit past the literal's name, the `)` under its `(` -- "far to the
right but clear". A literal that would pass the width there moves beneath its
callee, one unit past it, and a long link before a long receiver goes to its
own line first:

```rust harsh
cards <- push (Card\
                   id = 2
                   title = String.from "Review"
              )

cards <- very_long_method_called_push
             (Card\
                  id = 2
                  title = String.from "Review"
             )
```

## Macros: three rules

1. **A Harsh macro's stream is Harsh.** A `~` macro is written in Harsh and
   expanded by `hrs`.
2. **A Rust macro's own language is Rust; Harsh goes in holes.** A `!` macro
   that takes a language of its own takes it in braces, as its documentation
   shows; Harsh reads none of it. Wherever that language takes Rust code, a
   hole `@: … :@` holds the Harsh for it — a value, a child, a format slot
   inside one of its strings. One rule; no positions to learn.

```rust harsh
rsx! {
    button {
        onclick: @: move |_| n <- set 0 :@,
        "reset"
    }
    strong { {@: n$ :@} }
    p { "count: {@: n$ :@}" }
}
```

3. **The one exception: a list of values is juxtaposed.** When a Rust
   macro's stream is just comma-separated expressions, it is written by
   Harsh's rule for application: `println! "{} {}" a (b + 1)`, `vec! 1 2 3`.

**A hole of several lines** (B2 and B7, decided 2026-10-04): three layouts
are accepted and mean the same — the code on the next line after `@:`, the
code on the `@:` line with `:@` on its own line, and the code on the `@:`
line with `:@` ending the last. Lines beneath align with the code as
anywhere in Harsh (`else:` under `if`); a closure's body under
`onclick: @: move |_|:` is indented from that line. `hrs fmt` writes the last
layout, one space inside each mark and none between a mark and the DSL's
brace — `{@: n$ + 1 :@}` — except that a `:@` stays on its own line when the
line above ends in a `//` comment. Editors' Enter and Tab follow the same
columns.

**What a hole is** (decided 2026-10-06): a place where one Rust expression is
written in Harsh. It is not a block: it adds nothing around its Rust — no
braces, no `;`. Whatever the macro's syntax needs around it — a `;` between
`thread_local!`'s items, a `,` between attributes, braces — is the macro's
text, written outside the hole as its documentation shows. Several statements
in a hole's place are an explicit block, as anywhere a value is expected:
`@: { let v = Cell.new false; v } :@`. A hole's code is Harsh, so a mark
inside one of its strings, characters or comments is text; the hole ends at
the first `:@` outside them (0.7.3, Docreview's H11).

**How the converter finds Rust in a macro's body** (decided 2026-10-06). What
looks like Rust in a macro is the macro's own language, written in Rust's
syntax; the converter cannot know its meaning, only its shape. Its rule, one a
reader can apply by eye:

1. A hole may start after a top-level `:` or `=`, inside a brace pair by
   itself, or in a format string's slot — where macros put values — and,
   by the same reasoning (2026-10-12), in a paren splice among the DSL's
   text (Maud's `(items.len())`), after the DSL's own `for … in` or `if`
   (Yew's `{ for ITER }` too), and in an arm's pattern, future or handler (a
   block handler is one value, `=> @: do: … :@`). In markup a bare `>` ends
   the tag; in a tree or a list of arms it is a comparison. The intuition,
   for authors and converter alike: a hole goes wherever the library's
   documentation writes a Rust expression (`MACROS.md` has the catalogue). What
   looks like Rust is made a hole, as far as it can be (the user's ruling,
   2026-10-12): in a DSL's string, a slot that Rust's parser reads as an
   expression, other than a plain name or a position, becomes one --
   `"Hello {@: name <- to_uppercase$ :@}"`, its spec outside,
   `{@: v <- len$ :@:>4}`. The converter cannot tell a format string from
   text, so a Leptos string's slot becomes one too; it comes back the same.
2. It ends at the segment's end: the next top-level `,` or `;`, the end of the
   line, or the closing bracket.
3. It covers the longest stretch from such a start to that end that Rust's own
   parser reads as one expression.

| Rust | Harsh |
| --- | --- |
| `static FLAG: Cell<bool> = Cell::new(false);` | `static FLAG: Cell<bool> = @: Cell.new false :@;` |
| `onclick: move \|_\| n.set(0),` | `onclick: @: move \|_\| n <- set 0 :@,` |
| `p { {n() * 2} }` | `p { {@: n$ * 2 :@} }` |
| `quick_error!`'s `from()`, `display("…", err)` | unchanged: no `:` or `=` before them |

In the first row, `Cell<bool> = Cell::new(false)` after the `:` is not an
expression, so the hole starts after the `=`. A hole whose Rust would not come
back identical is never written: the conversion stops, naming the line (no
silent fallback, ruled 0.1.25), so a macro's body always survives the round
trip or is not converted at all.

Braces delimit a macro's token stream; parentheses isolate Harsh. Inside a
stream, the braces belong to the macro: in `strong { {@: n$ :@} }` the inner
braces are Dioxus's own, and the hole only replaces the Rust inside them.

## Matrices: a view is a value

```rust harsh
let a = m~ [1.0 2.0 3.0; 4.0 5.0 6.0; 7.0 8.0 9.0]
let x = a[0, 1]                           // one element
let w = a <- view (1..) (..=1)            // a view: borrowed, nothing copied
let c = a <- slice (0..2) (..)            // a copy: a matrix of its own
```

`a <- view_mut rows cols` writes through, `a <- view_mut 0 (..) <- fill 0.0`.
A view holds a reference to its matrix and its window, so the borrow checker
guards it as it guards `&v[1..3]`. `&a[0..2, ..]` is refused (rustc's error):
Rust's `Index` must return a reference, and a window is not something stored
(decided 2026-09-25, built 0.1.37). `hrs_std` has no `unsafe` code, and since
0.6.4 forbids it.

## Projects: `Hrs.toml`, and three intents

- **`Hrs.toml`** sits beside `Cargo.toml` and lists Harsh's dependencies,
  `hrs_std` included; `Cargo.toml` keeps Rust's. Procedural-macro crates stay
  in `Cargo.toml`. `hrs add` writes to `Hrs.toml`, `cargo add` to
  `Cargo.toml` (0.3.0).
- **Harsh crates** exist to be a level above Rust: like Rust's non-macro
  crates, they provide code — types and functions — to the main crate.
- **Three intents**, by how the project is made and where it is published:

| | Published to Harsh's registry | Published to crates.io |
| --- | --- | --- |
| **A Harsh project** (`hrs new`) | #1: a Harsh crate | #2: a Rust crate written in Harsh |
| **A Rust project** (`cargo new`) | — | #3: Harsh files in a Rust crate |

The commands (decided 2026-10-04):

| Step | Command |
| --- | --- |
| A program | `hrs new app` — `src/main.hrs`, `[[bin]]` |
| A library | `hrs new --lib geometry` (or `hrs new geometry --lib`) — `src/lib.hrs` with one public function and a test, `[lib]` |
| #1, to Harsh's registry | `hrs build`, then `hrs publish` |
| #2, to crates.io | `hrs build`, then `hrs -c publish` -- cargo on `export/` (0.9.0; it was `hrs export`) |
| #3, Harsh files in a Rust crate | `hrs src/a.hrs src/b.hrs`, `hrs --check …` in CI, `cargo publish` — settled |

- **#1 or #2 is chosen when publishing, not when creating:** the same library
  can go to Harsh's registry and, as Rust, to crates.io.
- **Until the registry opens, `hrs publish` checks the package and stops:**
  `name`, `version`, `description` and `license` present, and every Harsh
  dependency by version rather than by path — then a message naming the two
  ways to share today.
- **`hrs -c publish` warns** when `description` or `license` is missing,
  which crates.io requires, and refuses a Harsh macro crate.

### Two passes; the generated project is `target/src/` (decided 2026-10-06; the folder is `export/` since 0.9.0, below)

`hrs` builds in two passes. **Pass 1** reads `Hrs.toml` and the `.hrs` files
and writes an ordinary Rust project into `target/src/`, mirroring `src/`
(`src/server/db.hrs` is `target/src/server/db.rs`), with its own
`Cargo.toml`. **Pass 2** is Cargo, or any Rust tool, working there; it never
sees `Hrs.toml`, which is pass 1's alone.

- `Hrs.toml` lists Harsh's dependencies only; everything Cargo installs stays
  in `Cargo.toml`. A crate named in both is refused with a message.
- The project's top-level entries, folders and files (`assets/`,
  `migrations/`, `Dioxus.toml`, …; not `src`, `target`, hidden ones, nor the
  `Cargo.toml`, `Cargo.lock` and `Hrs.toml` that `hrs` writes there itself)
  are mirrored into `target/src/`, so paths rooted at `CARGO_MANIFEST_DIR` --
  `asset!`, `include_str!(concat!(env!(…)))` -- and tools reading their own
  configuration, like `dx` with `Dioxus.toml`, find the real files (files
  since 0.7.3, Docreview's H12). A mirror, not symbolic links (decided
  2026-10-12, 0.8.2, ShopBill's S7): real folders, each file a hard link to
  the project's (a copy where a link cannot be made), followed at every pass
  1. Dioxus's `asset!` resolves a link and requires the file inside the
  crate, and a symbolic link led back out to the project.
- `hrs -- <program> [args]` runs pass 1, then any program inside
  `target/src/`, found as the shell finds it -- the first of its name on
  PATH, or the path written (decided 2026-10-12, 0.8.0). Harsh arbitrates no
  conflict between programs of one name (Dioxus's `dx` and Deno's): `hrs
  which <program>` lists them in order with their versions, `hrs --` notes
  when PATH holds several, and the programmer decides -- PATH order or a
  path. `hrs dx`, one library's name built into Harsh, is retired and
  refused, naming `hrs -- dx …`. No `[tools]` table: a second resolver would
  let `hrs -- dx` and the terminal's `dx` differ.
- Before 0.7.0 the folder was `target/hrs/`; `hrs build` refuses a
  `Cargo.toml` still pointing there, and `hrs migrate` updates it once.

### The Rust project is `export/`, at the root (decided 2026-10-14, 0.9.0)

Found by `cargo leptos`, which looked for a `.gitignore` beside the
generated Rust in `target/src/`. The user's ruling: `target/src/` was there
for whoever wants to read the Rust, and nesting the Rust project inside
cargo's own build folder is a mess. A Harsh project has no `target/` at its
root; it has `export/`, the whole Rust project generated from the Harsh, and
cargo's `target/` is inside it.

- **`export/`** holds only Rust: `export/Cargo.toml` (the project's, with its
  Harsh crates added), `export/src/**.rs` (pass 1's output, line for line,
  not formatted, so the source maps hold), the project's other files
  mirrored -- hidden ones too, but not `.git`, `.hg`, `.svn` -- and
  `src/`'s files that are not Harsh, beside the transpiled ones. It builds
  with cargo alone, and is what crates.io gets.
- **`.hrs/`** holds `hrs`'s own files, which are Harsh's, not the Rust's:
  the source maps, the stamp, the proc-macro runner, the distribution it
  builds with.
- **The manifest is written, not linked:** cargo reads a target's path from
  the folder it found the manifest in (tried before building). So a
  project's `Cargo.toml` names no generated path; `hrs migrate` rewrites
  `target/src/` to `src/`.
- **`hrs_std` is folded in:** the part a crate uses is its own module,
  `export/src/hrs_std/`, its paths `crate::hrs_std::…`; its dependencies
  (`nalgebra`, `num-traits`) are in `export/Cargo.toml`. A Harsh library by
  path is named there by its own `export/` and its version; the project's
  `Cargo.toml` never lists it.
- **The commands:** `hrs build`, `run`, `test`, `check`, `lint` and `hrs --`
  work on `export/`; `hrs -c <cmd>` is `cd export && cargo <cmd>`, after
  pass 1, and `hrs -c publish` publishes to crates.io; `hrs publish` is
  Harsh's registry, and leaves `export/` out as `cargo publish` leaves
  `target/` out. `hrs export` and `hrs cargo` are retired, each naming its
  replacement.
- **A program runs where the user is,** as `cargo run` runs it: `hrs run`
  gives cargo `export/Cargo.toml` from the user's folder, so the program's
  relative paths are the project's, not the mirror's (`hrs -c run` is cargo
  in `export/`, literally).
- **`Cargo.lock`** stays at the root, copied into `export/` and back.
  `hrs new`'s `.gitignore` is `/target`, `/export`, `/.hrs`.
- **A workspace has one `export/`, at its root** (the user's option A of
  three): the whole workspace as Rust -- the root's `Cargo.toml`, each Harsh
  member transpiled at its place (`export/app/src/main.rs`), each Rust
  member mirrored -- with one `target/` and one `Cargo.lock`; a member has
  no `export/` of its own, and its `hrs` files are under the root's
  `.hrs/members/`. Rejected: an `export/` per member (several `target/`
  folders, crates built twice, no place where cargo sees the workspace),
  and taking Harsh members out of cargo's `[workspace]` into `Hrs.toml`
  (the workspace listed in two files).

## Layout of a list after `=` (decided 2026-10-06)

A list that does not fit after `=` goes on the lines beneath, bracket
included, one unit in -- as `hrs fmt` places any value that does not fit
after `=`:

```rust harsh
let events =
    [
        Event.PageLoad,
        Event.Click 20 80,
    ]
```

## What a hole is, for the converter (decided 2026-10-12)

**A hole is a Rust expression in a macro's body that calls on something
bound outside the DSL's own language, or uses an operator.** The bindings: a
variable, a function, a name the DSL binds itself (Leptos's `let:item`,
`for item in …`, `select!`'s `Some(v)`), an expression's own closure
parameters. The operators are functions too -- `+` is `Add::add` -- and the
access operators `.` and `::` count. `=` does not: assignment has no trait.
**A single word is exempt**: `{count}`, `(title)`, `=> n`, `4`.

```rust harsh
p { "{count} of {@: items <- len$ :@:>4} {{literal}} {x:?}" }
let rows = sql! { SELECT name FROM orders WHERE total = @: price * 2 :@ }
```

- Who is bound is a table, never a guess from case or layout: the standard
  prelude, the file's items, the names its `use`s import, the bindings in
  scope at the macro call (the function's parameters, its `let`s, `for`s and
  patterns), and the DSL's own.
- A glob import (`use leptos::prelude::*`) brings names nobody can list
  without the crate. A stretch built only from them and with no operator --
  Leptos's `fallback=|| view! { … }`, Yew's `classes!("btn", "big")` -- is
  left as written, and `hrs-from` names the line in a warning; an author may
  write the hole.
- Text the DSL owns stays, however Rust-like: `quick_error!`'s
  `display("…", err)` calls on nothing bound and uses no operator. An
  operator decides alone: SQL's `price * 2` is a hole.
- Where to look is unchanged -- the places above, format slots first -- the
  table decides. The transpiler keeps no such table (`GOVERNANCE.md`).

## Layout of a long chain of one link (decided 2026-10-12, Docreview's H9)

A chain of one link stays on its line, however long:
`let label = message <- subject_line_for_privilege_log_with_redactions_applied$`.
When long arguments make it long, the rule for long calls applies to the
method: the chain moves after its `=`, and its arguments go beneath the
method, one unit past it -- moved and listed together, never moved alone.
Short enough, it stays on one line.

```rust harsh
let mid = msg <- subject first_custodian_name_argument b
let label =
    message <- subject_line_for_privilege_log
                   (first_custodian_name_argument)
                   (second_matter_reference)
```

## Enter after a call still waiting (decided 2026-10-12)

After a call to a declared function given fewer arguments than it takes,
`let s = add 1` with `add` taking two, Enter lands one unit past `add`, where
the next argument goes. A pipe makes the call a partial, complete: after
`let p = 3 |> add`, Enter stays at the statement's column. The editor reads
the arity table for this alone (`GOVERNANCE.md`).

## Layout of `&` (decided 2026-10-06)

*Superseded on 2026-12-02 (0.12.0): a tight `&` after a space starts an argument, `myfunc &arg`, and `hrs fmt` no longer adds or removes parentheses; below.*

A reference is written tight, bit-and spaced, so the two never look alike:

```text
myfunc (&arg)          // a reference passed to a function: isolated, tight
myfunc (&mut arg)
Some &arg              // after a constructor, a single argument: bare
operand & operand      // bit-and: spaced, like every binary operator
```

`hrs-from` writes this layout and `hrs fmt` normalizes to it -- `& arg` is
`&arg`, `a&b` is `a & b`. The transpiler accepts any spacing: meaning never
depends on it.

## The rulings of 2026-11-29 (CarLab's issues, 0.11.0)

Each rule holds wherever its construct stands -- at a statement's start,
after `=`, `=>`, `return` or `break`, inside a group, nested in another --
because the rules apply recursively, never case by case.

**A body is indented relative to its header.** `else:` stands under its
`if`, always. A block value after `=` or `=>` starts its own line, one unit
in -- the formatter's standard (after `return` or `break` it stays on their
line, since 2026-12-01, below):

```text
let x =                 // hrs fmt writes this
    if c:
        1
    else:
        2

let x = if c:           // handwritten: accepted, the body relative to `if`
            1
        else:
            2

let x = if c: 1 else: 2 // short branches: one line, kept by hrs fmt
```

Since 0.11.0 an `else:` anywhere but under its `if` is refused by `hrs
check` and `hrs build` (the brace languages' habit, `else` where the `if`'s
line begins, was read as a compromise until then); `hrs fmt` moves it --
see *Which tool does what*, below.

**`return` and `break` take their value bare** (`break P\ x = 3, y = 4`,
as `return P\ ...`). Their layout is the ruling of 2026-12-01, below: the
value stays on their line. (Until then the formatter put a multi-line
literal on the next line, `return` / `LiveData\` -- reversed, since a bare
`return` returns nothing.)

**A range's bound that is not an atom is isolated**, at either end, with
`..` or `..=` -- the isolation rule, which a range of atoms (`f 0..3`, an
argument) makes necessary:

```text
&v[(a <- len$ <- min 1)..]      &v[n..(g n)]
&v[(a <- len$)..]               (0..=(g n))
&v[n + 1..]                     // an operator binds looser: bare
&v[start..sig[q]]               // a tight index is part of its atom: bare
```

The Rust carries no parentheses it does not need: `hrs` drops them where
rustc's `unused_parens` would warn, and around a range's bound, so Rust ->
Harsh -> Rust comes back exactly. (Widened 2026-12-01: around any postfix
chain, below.)

**An empty item body is `\ ()`.** `\` declares the body inline and `()`
says it is empty; nothing on the next line can be taken for it.

```text
impl<T: Clone> Marker for T\ ()     // impl .. {}
trait Marker\ ()                    // trait Marker {}
struct Braced\ ()                   // struct Braced {}
struct Unit                         // struct Unit;  -- a unit struct
mod inner\ ()                       // mod inner {}
mod other                           // mod other;    -- a module file
fn noop$: ()                        // a fn's body is a statement block
```

**Parens belong to the argument they isolate** (2026-11-30): a multi-line
argument's `)` ends its last line, never a line of its own. A block inside a
group has its body one unit past its own header, wherever the group stands:

```text
thread.scope (|s|:
                  let _ = s <- spawn (move ||:
                                               value += 1))
<- map (|c| Dtc\
                code = u32.from_le_bytes ([c[0], c[1], c[2], c[3]])
                status = c[4])
```

`move` is a modifier: the closure's header is its `||`.

**Isolation parens are not call syntax** (2026-11-30): they belong to the
argument they isolate, not to the function's name, so a `(` never ends a
line after its callee (`<- map (` / `|n|:` is the style of JavaScript). A
short callee keeps its argument on its line; when the argument, its body
one unit past its header, would pass the width, the `(` goes down with it:

```text
<- map (|n|:                    v <- apply_this_function_to_every_element_of_it
            n * 10)                  (|n|:
<- collect$                               k + 1)
```

A `)` after a line comment stays alone. A block ending with its discard
line `()` closes as `())`.

**Tuples, arrays and `use` groups** (2026-11-30, replacing the leading-comma
layout of 2026-10-16, for consistency and because it nests): a space inside
the brackets; a long one has its opener with the first item, the items
under it and the closer ending the last. A `use` group, Rust's `::{}`, is a
path: one line while it fits, folded under the path's first dot when it
does not. Isolation parens stay tight; so do a slice type `[i32]`, a repeat
`[0; 4]` and a one-item `[7]`. Tuples in types and patterns are tuples too.
The transpiler reads the tight forms as well; trailing commas are as
written:

```text
let xs = [ 1, 2, 3, 4 ]              use std.io.( self, Write )
let t =                              use std.collections.hash_map
    ( "longvalues",                         .( Entry,
      12,                                      HashMap )
      "relatively long" )            fn f$ -> ( i32, String ):
```

**A literal inside an array or a tuple is isolated** (2026-11-30): the
bracket's commas and the literal's are two kinds, and only isolation parens
tell them apart -- the last item too:

```text
let events =
    [ Event.PageLoad,
      (Event.Paste\ text = String.from "hi", at = 3) ]
```

**A long call puts every argument beneath it**, one unit in, one per line --
its first argument too (a template string is an argument):

```text
format!
    "ignition {}, level {}"
    (if self <- ignition:
         "on"
     else:
         "off")
    (self <- level)
```

**A chain inside an argument** follows the chain rule where it stands.

**What is too long, wherever it stands** (2026-11-30, the recursion check,
c02, c05, c07):

- An isolated literal whose line passes the width goes one field per line,
  the fields past its name -- measured where it will stand.
- An arm's value too long goes to a fresh line, one unit in (the rule of
  2026-09-29 for a value after `=>`).
- An inline `if c: a else: b` split in two lines (rule 4) that is still too
  long takes the block form, each value beneath its branch.
- A long callee sends its argument down, `(Card\` on the next line, only
  when that gains two units or more.
- A template string counts as a long argument when it is half the width or
  more -- a sentence, not a row of `{}`; a row of short arguments keeps its
  line (the rule of 2026-09-29).

## Which tool does what (0.11.0, 2026-11-30)

`hrs check` and `hrs build` refuse a wrong layout; `hrs fmt` fixes layout
and never stops to ask -- `hrs fmt --check` lists, `hrs fmt --diff` shows
the change first. A layout the formatter can fix is refused by the
compiling tools with the fix named:

```text
error: `else` goes under its `if`, at column 4 ... `hrs fmt` moves it
```

What only the writer can decide is a syntax error for every tool, the
formatter included, which reports it and leaves the file as written: an
unisolated literal inside an array or a tuple, whose items only the writer
knows. The converter writes the 0.11.0 layout natively.

## The rulings of 2026-11-30 (0.11.0, the last findings)

**`P\ ()` is the literal, and the pattern, with no fields** -- Rust's `P {}`,
spelled as the empty item body is (`struct P\ ()`): `\` opens the fields
and `()` says there are none. `match v\ () =>` is still the arms opener
followed by the unit pattern. The converter writes it for `P {}`.

```text
let e = Empty\ ()               // let e = Empty {};
Empty\ () => "empty"            // Empty {} => "empty",
```

**A call on a value juxtaposes like any call.** A group's value applied,
`(|x, y| x + y) 4 5`; a call's result called, `(adder 2) 3` -- isolated, as
`(f src).0` is. A block-bodied group keeps its parens when it is called or
followed by a chain: `(||: .. )$` is `(|| { .. })()`.

**A range's bound that is a call is isolated**, `0..(half 6)` (the C3
ruling); the error for `0..half 6` names that form -- it pointed at the `0`,
"a literal cannot be applied".

## Open for review

- **`a[i, j]` beside `a[(i, j)]`.** As built, `a[i, j]` reads one element of a
  matrix — Julia's spelling — and becomes Rust's `a[(i, j)]`; `a[(i, j)]` gives
  the same Rust. A matrix is built with `m~ […]`; `[i, j]` is an array.
  *Ruled 2026-12-03: both stay, and the books teach `a[i, j]`.*

## The rulings of 2026-12-01 (0.11.0)

*The range rules here -- `g (a)..(b)` is `g(a..b)`, `half 6..x` is `half(6..x)` -- are superseded by those of 2026-12-02 (0.12.0), below: a range is never an atom.*

**Parentheses only group.** `(a)` is `a`; a pair of parentheses is
necessary or not, and never more. An argument that starts with a group and
goes on is one atom and keeps every token: the group gives the atom, a range
is built from atoms, and only then is anything applied.

```text
g (a)..(b)              g(a..b)
take (1)..(split n) 2   take(1..split(n), 2)
g (v)[0]                g(v[0])
g (add 10)$             g(add(10)())
show (f src).0          show(f(src).0)
h (g a)..b              h(g(a)..b)            (h (g a))..b   h(g(a))..b
```

Until then an argument whose first token was `(` was taken for a group, and
writing the call dropped the wrong tokens -- `g (a)..(b)` was `g(a)..b`,
silently, in every release since ranges became atoms.

**A range's bound that is a call is isolated**, whatever the range starts
with -- a name, a literal, a group, nothing -- in an index too: `x..h a`,
`0..half 6`, `x..(split n) 2` and `v[x..h a]` are refused, one message,
naming the form: "a range's bound that is a call is isolated: `x..(h ..)`".
With a function before it the range is an argument, `take x..(split n) 2` is
`take(x..split(n), 2)`, and rustc judges it against `take`. `half 6..x` is
`half(6..x)`; who means `(half 6)..x` writes it so.

**A bare `return` or `break` returns nothing.** A deeper line after it is a
syntax error for every tool, `hrs fmt` included -- which was meant, the value
on the `return` line or a line at its level, is the writer's. The value stays
on the `return` or `break` line: a chain's arrows under its first arrow (one
unit past a long receiver), a literal's fields one unit past its name, a
block value's body relative to its own header.

```text
return items <- iter$                   return very_long_item_name
             <- filter (|n| **n > 10)              <- iter$
             <- sum$                               <- sum$
return LiveData\                        return if c:
           rpm = 0.0                                1
           coolant_c = 20.0                     else:
                                                    2
```

**No unnecessary parentheses, either way of the round trip.** `hrs` writes
only the parentheses Rust needs: none around one name or literal, none
around a postfix chain -- a call, a method call, a field, an index, `?` --
since it binds tighter than any operator (`(f x) + 1` is `f(x) + 1`,
`(r <- v) > 50.0` is `r.v > 50.0`), except `(self.f)(x)`, which calls the
field; none around a struct literal that is a receiver, except in the head
of an `if`, `while`, `match` or `for`. Inside a macro's arguments only a
range bound's go, since a macro reads its tokens as it likes. A Rust file
with redundant parentheses therefore comes back without them;
`hrs-from` writes only those Harsh needs: `h a..b`, `g v[0]`, `g (f s).0`,
`take 1..(split n) 2`. Necessary isolation stays: `x..(h a)`, `(p <- x)`.

*Why by precedence, not by who wrote them* (ruled 2026-12-01). No tool can
tell a programmer's own unneeded parentheses from the others: nothing
records who wrote a pair. Three ways were weighed. Dropping only where rustc
warns kept every pair elsewhere, Harsh's isolation parentheses included,
`(r.value) > 50.0`. Tracking who wrote each pair would need a mark carried
through `hrs-from`, the transpiler, `hrs fmt` and the language server, and
would give parentheses a second meaning. Dropping by precedence needs no
detection: parentheses only group, so a pair the grammar does not need
carries no intent to keep. Rust that comes in as `(a.b()) + 1` comes back
`a.b() + 1`, the same program, as rustfmt normalises whitespace. Two limits
stay: inside a macro's arguments only a range bound's parentheses go, since
a macro reads its tokens as it likes; and `hrs fmt` leaves the Harsh's own
parentheses as written -- only the Rust loses them.

**rustfmt lays out the exported Rust.** `hrs` owns the tokens, rustfmt the
whitespace: each changed file goes through rustfmt (stdin, all at once, `use`
and `mod` order kept), and the source map is carried over by matching the two
texts token for token. A file rustfmt refuses, or no rustfmt, keeps `hrs`'s
layout. `HRS_NO_RUSTFMT` turns it off.

**The `hrs-from` gap** after a literal over lines followed by a chain is
gone: a literal that is a chain's receiver goes on one line, and `hrs fmt`
breaks it when it is too long.

## The rulings of 2026-12-02 (0.12.0)

**Rust's precedence carries over; spacing must agree with it.** The meaning
of a line is Rust's precedence, with juxtaposition binding like Rust's call
(the Book's 2.8 sets out the levels, early, where the reader needs them).
Harsh refuses only where the spacing says otherwise: an operator written
tight binds, to the eye, before what is spaced around it, so when one of its
operands holds a space -- a call, a spaced operator -- the line is refused,
the message naming both ways to isolate it. Equal spacing never misleads.

```text
let n = 2 + fun x - 1       accepted: 2 + fun(x) - 1
let n = fun &x + 1          accepted: fun(&x) + 1
let n = fun x+1             refused: x+1 looks bound first
let n = fun &x <- len$      accepted: fun(&x).len()
let n = fun &x<-len$        refused
let n = !contains xs 3      accepted: !contains(xs, 3)
let n = -fun x              accepted: -fun(x)
for i in 0..n - 1:          refused: 0..n looks bound first
for i in 0..n-1:            accepted: 0..(n - 1)
for i in 0..(n - 1):        accepted
let r = a + 1..b * 2        refused
let r = (a + 1)..(b * 2)    accepted
take 0..3                   refused: by precedence take(0)..3
take (0..3)                 take(0..3)
half 6..x                   refused, the same
(half 6)..x                 half(6)..x
x..half 6                   refused: by precedence x..half(6)
x..(half 6)                 x..half(6)
```

This replaces the "range of atoms is one atom" rule (2026-10-05), which was
an exception to precedence -- `half 6..x` read `half(6..x)` -- and the
isolation of a call inside an operation ruled on 2026-12-01 and never built.
`<` and `>` written tight were left to rustc, a generic list being tight
too, until the rulings of 2026-12-03 (below): they are judged like the rest.

**A prefix starts an argument.** Written tight against its atom with a space
before it, `&`, `&mut`, `&&`, `-`, `*` and `!` start an argument, which takes
that atom with its own postfixes: `fun &x &b c &d`, `f -1`, `f *c`, `f !ok`,
`fun &v[0]`, `fun &(a + b)`, methods too, `guess <- cmp &secret`. Spaced,
the symbol is the binary operator: `a - b`, `a & b`. Tight on both sides it
is the operator too, `a-b`, `a*b`, `flags&mask` (the last refused for a
day, until the user's ruling of 2026-12-03: `&` follows the rule like the
others). `a -b` is a call, `a(-b)`, never a subtraction, and stands
only if it is valid Rust. At the head of an expression a prefix binds after
the call and the chain, as in Rust: `-fun x` is `-fun(x)`, `&self <- items`
is `&self.items`, `-x <- abs$` is `-(x.abs())` (Rust's own trap). This
replaces the isolation of a reference argument (2026-10-05) and the
constructor's exception, `Some &x`, which is now the rule's ordinary case.

**`<-` is Rust's `.`, always.** `x<-y` is the field `x.y`; the comparison is
`x < -y` or `x< -y`, as Rust requires. `<-` is spaced on both sides or tight
on both; `x<- y` and `x <-y` are refused. `hrs fmt` and `hrs-from` write the
spaced form; a tight one written by hand stays. (2026-10-04 refused every
tight form, after `t<-below` compiled as a field access; the comparison was
the misspelling, and Rust's own lexer refuses `x<-y` as a comparison.)

**What each tool does with parentheses.**

- `hrs fmt` formats: whitespace and layout. It never adds or removes a token
  and never respaces a line into a refused form -- `0..n-1` stays tight. It
  may collapse `((x))` to `(x)`; it does not yet. Its constructor rule
  (`Some (&1)` to `Some &1`) and its `\ ()` for an empty item body are
  retired.
- `hrs` writes Rust with only the parentheses Rust needs, by precedence --
  except around a range bound that holds an operator, `0..(n - 1)`, which
  stays in the Rust, where rustc does not warn and the reader is spared the
  look of `0..n - 1`.
- `hrs-from` writes Harsh with only the parentheses Harsh needs, the spacing
  rule included: Rust's `0..n - 1` is `0..(n - 1)`, `take(0..3)` is
  `take (0..3)`, `f(&x)` is `f &x`, `v.len()-1` is `v <- len$ - 1`.

The round trip `hrs build` -> `hrs-from` -> `hrs build` is stable: the second
Rust is the first. Readability parentheses written by hand stay in the Harsh
-- `hrs fmt` keeps them -- and the Book encourages them where the reader
might hesitate; they do not survive a trip through Rust.

## The rulings of 2026-12-03 (0.12.0)

Ruled before the user writes Harsh himself and before the video tutorials,
so that what they teach keeps working.

**A1: a tight `<` or `>` is judged like every operator.** `f a<b` is refused
as `f a<=b` already was: by precedence it is `f(a) < b`, and it looks like
`f(a < b)`. The angles of a generic list are not judged: after a `.` (the
turbofish, `parse.<Vec<u8>>$`), in a type (after `:` or `->`), on an item's
header line, and in a qualified path, `<Dog as Animal>.name$`.

**A2: an operator is tight on both sides or spaced on both**, as `<-` is.
`x+ 1`, `f flags& mask`, `x< -1`, `a ||- b` are refused; the message names
both spellings, `x+1` and `x + 1`. Space on the left only, `a -b`, is not an
operator: it starts an argument. `hrs fmt` leaves a refused line as written;
`hrs-from` spaces the one-sided operators a macro's tokens can leave in Rust,
`y> x` to `y > x`.

**A4: `a[i, j]` and `a[(i, j)]` both stay**; the books teach `a[i, j]`.
Closes the question left open since 2026-10-13 ("Open for review", above).

**Parentheses only group, so `(- 1)` is `- 1`, which is `-1`.** Rust has no
negative literal in an expression: `-1` is the negation of `1`, spaced or
not. Parentheses never make a function, so the operator sections of Level 1
are not `(+ 1)`.
*Superseded on 2026-12-06 (0.14): a unary minus stands against what it
negates, so `(- 1)` is refused and `(-1)` is `-1`; see "0.14.0", below.
Parentheses still only group.*

**Operator sections have their own bars: `||+ 1||` is `|x| x + 1`.** A right
section, `||op e||`, is `|x| x op e`; a left one, `||e op||`, is
`|x| e op x`. The opening `||` is spaced on its left and tight against what
follows it; the closing `||` is the next at the same depth, tight against
what precedes it. The parameter is the first of `x`, `y`, `z`, `v` the
section does not name: `||* x||` is `|y| y * x`. The operators: `+ - * / %
== != < > <= >= && & ^ << >>`. `|| -1` is still a closure that takes
nothing -- its bars are spaced and no `||` closes it -- so `||- 1||` and
`|| -1` differ only by the closing bars, Haskell's `(- 1)` trap on a smaller
scale. A section's inside follows the spacing rule: `||+f a||` is refused,
`||+ f a||` is `|x| x + f(a)`. Not breaking: every section was refused
before. `hrs-from` writes a closure as a closure.

## The rulings of 2026-12-04 (0.12.0)

**Function composition has its own operators.** `f <<| g` is f after g, the
mathematical `f ∘ g`: `move |x| f(g(x))`. `g |>> f` is the same function in
the pipes' order. `•` (U+2022, the bullet: Option-8 on a Mac, Alt-7 on
Windows) is the typed form of `<<|`, and `∘` (U+2218, the ring operator) is
accepted too -- the form a ligature font or an editor may draw, as `===`
is drawn as three bars. The degree sign `°`, which looks like `∘` and is one
key on a Mac, is refused, naming `∘`. A macro's brace body is its DSL's own
text: composition is not rewritten there (nor are sections).
Each side is one atom; a chain reads one way (`f <<| g <<| h` is
`f(g(h(x)))`), and mixing `<<|` and `|>>` is refused. The pipes cannot
compose: `f |> g` passes `f` to `g`, which `f |> apply_twice` needs, and
Harsh cannot tell the two apart without types. Considered and declined:
`</` (HTML's closing tag, in `view!` and `html!` bodies), `<\` (`\`
already opens a literal), `f * g` (multiplication), `f $ g` (one space from `f$ g`, a call; and
Haskell's `$` is application), `f ~ g` (one space from the macro call
`f~ g`), `f ? g` (Rust's try operator). Not breaking: `|>>` was refused,
and `<<|` reached rustc as a shift and a closure.

**A closure's typed parameters are no old literal** (2026-12-04, a fix).
The check that refuses the retired literal spelling `P: field = value` read
`|m: String, a: u32| E\ msg = m, span = a` as one -- `a:`, then `msg = m` --
and refused it, naming `a`; the same closure without types passed. It now
skips a closure's parameter list, between its bars. Isolation was not the
issue: the line has one reading, and the literal's commas run to its end, as
in `<- map (|c| Dtc\` (the ruling of 2026-11-29).

## 0.12.1 (2026-12-05): an independent review, and the road to 1.0

ChatGPT reviewed 0.12.0 at the user's invitation; each finding was checked
against the source before anything changed. Four were real and are fixed:
an incremental build kept stale Rust after another file's signatures
changed; two functions of one name in two modules overwrote each other's
arity; a test counted the machine's own programs; the round trip compared
`(x,)` and `(x)` as equal. The fifth, manifests edited as text, is accepted
as a design point for 0.14.

**Arities are kept by path, and an ambiguous name is refused, not guessed.**
A partial application needs its function's arity. A path names the
function, so does a plain `use`, and a bare name means the function of the
line's own module; when none settles a name the project declares with two
arities, the pipe is refused and the paths are named. Harsh still has no
name resolution: a glob or a re-export is where it stops, and stopping is
safer than a closure of the wrong width.

**A `use` is read where it stands, and only the proven lends an arity**
(ChatGPT's second review, the same day, reproduced before fixing). A `use`
belongs to its block -- module, function or nested block -- and is seen
from inside it only; `as` is followed. The nearest `use` comes first, then
the line's module, then a bare name every function of which agrees. A path
or `use` naming nothing in the project is unknown, never lent the arity of
a project function with the same last name. A path is read as Rust reads
it, from the line's module or from `crate`, `self`, `super` -- not as the
end of any project path (ChatGPT's third review: an unused local
`spare.vendor.stats.max` refused a dependency's `vendor.stats.max`). Three outcomes, kept apart:
proven internal (its arity), unknown (the atoms are the call; rustc
checks), conflicting (refused). Deferred to 0.13, as leads: value
shadowing, visibility, re-exports, associated functions by type, separate
Cargo targets.

**The binding first, then its arity** (ChatGPT's fourth review, of the
third 0.12.1 build). A local closure `let scale` took an unrelated
`other.scale`'s arity, and dropping the suffix match had made `use math.*`
then `ops.scale` lose the closure 0.12.0 wrote. A pipe now asks which
binding its name reaches -- a local value, the nearest `use`, the line's
module, the nearest globs, in Rust's order -- and reads only that
declaration's arity. The project-wide "every function of that name agrees"
shorthand is dropped: it could not say what a local value denotes, and
globs cover what it served. Only two globs bringing in different functions
of a name are refused. Rules for its tests: an unreachable declaration
cannot change a pipe; every way of reaching a function gives the same pipe.

**Block by block, not locals first** (0.12.2, from ChatGPT's review of
0.12.1's fourth build). "A local value first" was too broad: it let an
outer `let scale` beat an inner block's `use math.scale`, and 0.12.0's
program broke. Rust resolves a name block by block from the use outwards,
and so does a pipe: in each block a `let` before the call (or the
function's parameter) comes before that block's `use`s; the module's own
functions come before its globs. An import's leading name is read in the
block that declares it (`use math as m` then `use m.*`; an inner `use
second as m` does not redirect the outer glob). A partial's remaining count
belongs to the `let` that made it, not to its name file-wide. Rule for
tests: a program that worked in an earlier release is kept as a test the
day it is found broken.

**An incremental build writes what a clean build writes.** The project's
arities and constructors are part of the stamp.

**Agreed with the user the same day:** Claude remains the main and final
executor; outside contributions pass the same gate. Syntax is frozen until
1.0 -- a new form needs a ruling naming the problem it solves; fixes and
refusals stay open. The road: 0.12.1 correctness; 0.13 invariant tests,
fuzzing and one release script; 0.14 module splitting, a TOML parser, the
language server in real editors; then a 1.0 candidate with a compatibility
promise and a quiet period. Pushed back on: the review's worry that the
spacing rules add whitespace sensitivity -- the rulings of 2 and 3 December
turned silent misreadings into refusals, one rule a newcomer learns.

## 0.13.0 (2026-12-06): verification, and the syntax freeze as a rule

### The syntax freeze (agreed 2026-12-05, the rule until 1.0)

No new syntax until 1.0. A new form is added only by a ruling that names
the problem it solves and why no existing form solves it; "it would be
nicer" is not a problem. Fixes stay open: a form that compiles to the wrong
Rust, a crash, a missing message. So do refusals: a form that reads two
ways may be refused, with a message naming the way to write it. A form the
freeze keeps out goes on the roadmap with its problem stated, for after 1.0.

### Every release closes with an independent review (agreed 2026-12-05)

ChatGPT gets the bundle alone, without the work behind it. Each finding is
reproduced before anything changes, then fixed with a test that would fail
on the wrong answer, and the bundle is rebuilt and reviewed again. A
release is ready when a review finds nothing; a finding after that goes
into the next release. Claude remains the main and final executor and
pushes back, with evidence, where a finding is wrong.

### How a pipe finds its function: the rest of Rust's rules (0.13)

From section 5 of ChatGPT's second review of 0.12.1, and its note on
0.12.2. Each case is a test that compiles and runs its program.

- **A closure's parameter is a local value**, like a `let`:
  `|scale| (2 |> scale)` calls the parameter, whose count Harsh never knows.
  A closure whose body is on its line makes its names locals of the whole
  line -- a pipe beside it on a function of the same name is a plain call,
  the safe side; a body beneath binds them in its block.
- **A module's `use` is one of its items.** A re-export -- `pub use
  inner.scale` in `api` -- makes `api.scale` reach `inner.scale`: by path,
  through `use api.scale`, through a glob re-export, renamed with `as`. A
  child's `use super.*` brings in the parent's private imports with its
  functions (the `mod tests` pattern). Each step is read in the module that
  declares it.
- **A glob brings in what it can see.** A private function, or a `pub
  (super)` one seen from outside its parent's module, is not a candidate,
  so it makes no false ambiguity; two visible functions of different
  counts are refused as before, as rustc refuses the name.
- **Each Cargo target is a crate.** Beside `src/lib.hrs`, `main.hrs` and
  every binary under `src/bin/` declares its own functions and reaches the
  library's by the crate's name (`[lib] name`, else the package's, `-` as
  `_`): `demo.scale`, `use demo.scale`. Without a library, `main.hrs` and
  the files beside it are one crate, as before.
- **A function a macro declares stays unknown**: the pipe is a plain call
  with the atoms given, and an unrelated function of the name lends
  nothing.

What the arity table holds grew with this -- each function's visibility and
each module's own `use`s -- and it still has one reader, the pipes
(`GOVERNANCE.md`).

### Invariants over the corpus, and what they found (0.13)

A clean build and an incremental one write the same Rust over every Harsh
project in the tree; `hrs fmt` changes no token and is idempotent over every
`.hrs` in it, the companions and the website included (the no-op test keeps
its own corpus: no gate forces the formatter on the books); the four ways to
compose give one Rust; and malformed input gets a message, never a crash --
corpus files mutated from a fixed seed, run in the tests (8 each) and in the
release check (64 each). The first runs found two crashes, both fixed with a
test: a `struct` with no name read past its line; and a macro whose
expansion holds more calls than it consumes doubled the file each pass and
exhausted memory before the 128-pass limit -- expansion now also stops past
500,000 tokens, naming the macro.

## 0.14.0 (2026-12-06): the last 0.x -- rulings of 6 December

**A unary minus stands against what it negates** (the user): `-y`, `(-1)`,
`x + -y`, `x - -y`. Written apart -- `x + - y`, `x - - y`, `x == - y`,
`let z = - y`, `(- 1)`, `0.. - 1`, a pattern `- 1 =>` -- it is refused,
the message naming the tight form. "The space in between is creating too
many problems and bringing no semantic nor stylistic benefit": beside `<-`
and the reserved `<<-`, a spaced `-` reads as a binary minus missing its
left side. Only `-`: `!` and `*` are not arithmetic and cause no issue;
Rust has no unary `+`, so `+x` is rustc's error, spaced or not. A minus
after an operand is binary, spaced or tight (`a - b`, `a-b`); a section's
minus is binary (`||- 1||` is `|x| x - 1`). `hrs-from` writes the unary
minus tight; `hrs fmt` reports the spaced form and leaves it. A `~`
macro's stream is its macro's, not judged. Supersedes "`(- 1)` is `-1`"
(2026-12-03). Breaking.

**`<<-` is reserved** (the user): in every spacing (`x <<- 1`, `x<<-1`,
`x <<-1`), for a binding form a later Harsh may have. A shift by a negative
is written `x << -1`. Until 0.14 `x <<- 1` meant `x << -1`; the form must
not change meaning after 1.0, so it is refused before it. `x >>-1` stays
`x >> -1` (`x >>- 1` is refused by the unary-minus rule). Breaking.

**Manifests are read and edited as TOML** (ChatGPT's finding 5 on 0.12.0):
`Cargo.toml` and `Hrs.toml` through `toml_edit`, which keeps comments and
layout when `hrs add` or `hrs migrate` writes one. Every form TOML allows
is read: a dependency in a table of its own (`[dependencies.mylib]`), a
dotted key (`mylib.path = …`), an inline table in any spacing, a quoted
key, a comment after a value; and every dependency table (`dev-`,
`build-`, `target.'cfg(..)'.`). `cargo metadata`, which the review also
suggested, is not used: it runs cargo, can need the network, and the
parser reads what `hrs` needs.

**The minimum Rust is 1.85** (the user): the TOML parser's, from 1.75.

**The general split of the large modules moves to after 1.0** (the user,
after weighing it): its benefit is maintenance only, with no effect on
performance or syntax; no bug came from file size, each file already has
one job, and before 1.0 it would cost churn and risk.

**0.14 is meant to be the last 0.x**: after it, a 1.0 release candidate
once ChatGPT's review is clean and the checks on his Mac pass (Miri over
`hrs_std`, a build with Rust 1.85, the language server in real editors,
`hrs check` in his projects), then a quiet period, then 1.0.

## 0.14.2 (2026-12-06): a pipe finds its function where Rust would

ChatGPT's review of 0.13 and 0.14.1 found four programs whose pipes took
the wrong arity; each was reproduced on 0.14.1 before the patch was taken,
and each is a test in `tests/arities.rs`. The patch is ChatGPT's (with
Astra's two corrections), reviewed by Claude: the code was read, the 491
tests and the nine review programs run, the corpus compared with 0.14.1's
(identical), and five more probes run on both versions.

**A closure's parameter belongs to its body.** In 0.13 a parameter
shadowed a function of the same name across the whole line, "the safe
side"; it was not safe, since the pipe beside the closure became a plain
call rustc refused. The body now ends at the closure's enclosing argument,
tuple element or statement.

**Each Cargo target owns the modules it declares.** A file's module comes
from following `mod name` declarations out from each conventional target
root (`lib.hrs`, `main.hrs`, `bin/*.hrs`, `bin/*/main.hrs`), no longer from
its path alone: `mod math` in a binary beside a library makes `math.hrs`
the binary's. Custom target paths (`[[bin]] path = …`) and Rust's
`#[path]` are not followed; such a file keeps the old rule, by its path.
The incremental stamp includes each file's owners, so moving a file from
one crate to another rebuilds it.

**A glob brings in only what the viewer may see**, as Rust does: each
module on the path must be visible, not only the function, and
`pub (crate)` stops at its crate, so a library's crate-private function is
not a binary's candidate. A re-export is followed from the module that
declares it, through private aliases there.

**A file two targets share must lower each pipe the same way** (approved
by the user, 6 December). Harsh writes one Rust file per Harsh file, and
cargo compiles it once in each crate that declares it. When a pipe would
need a call in one crate and a closure in the other, `hrs` now refuses it
and names both modules, asking for an explicit call or closure; until
0.14.2 it wrote the Rust for one crate and the other failed in rustc, or
did the wrong thing. This is a refusal, which the syntax freeze allows,
and no program that worked before is refused by it.

## 1.0.0-rc.1 (2026-12-06): the first release candidate

**The candidate comes before the review and the Mac checks** (the user).
ChatGPT's review and the checks on his Mac (Miri, Rust 1.85, `hrs-lsp` in
VS Code and Zed, `hrs check` in his four projects) run on rc.1; each finding
is fixed in the next candidate, and 1.0 follows the first candidate that a
review and the checks leave untouched.

**What 1.x promises is `COMPATIBILITY.md`.** Programs keep their behaviour,
not the text of their Rust; a refusal is added only where the program's
Rust was already wrong; new syntax comes in a minor release with a ruling;
a form leaves only in a major release, after a deprecation that `hrs check`
names.

**Three rulings, so that 1.0 does not freeze them by accident** (the user):

- **A pipe as a closure's whole body stays refused**: `|x| (2 |> f)`, not
  `|x| 2 |> f`. Accepting it later is a new form, possible in a minor
  release without breaking anyone; refusing it later would break.
- **A function reached by an explicit path is rustc's to check** for
  visibility. rustc already gives the right error; Harsh checking too would
  add code and no safety.
- **`pub (in path)` is read as Rust reads it**, from the item's own module:
  `crate`, `self` or `super` first, then `super`s or names, naming the
  module or one of its ancestors. Until rc.1 any path but `in crate.…` was
  read as private, the safe side; fixed now, because fixing it after 1.0
  could change what a pipe produces.


## 1.0.0-rc.2 (2026-12-07): what the first candidate's review found

ChatGPT's review of 1.0.0-rc.1 came with a patch; Claude reproduced each
finding on 1.0.0-rc.1 before taking it, and the patch went in unchanged.

**A round trip that exits 0 is not a round trip that works.** Three
programs of the corpus converted back by `hrs-from` and transpiled again,
with every status 0, and rustc refused the Rust that came back: a `vec!` of
struct literals, `FnOnce()` in a `where` clause, a C function-pointer type.
Comparing with the previous release kept the faults both shared. The
release check now has rustc type-check the returned Rust wherever the
original type-checks, and a control proves it fails on a broken one.

**Fixed with it**: `hrs new /a/path/name` names the package `name`;
`hrs_std`'s lock file matches its manifest (a `--locked` build refused);
the Mac checklist runs Miri in `hrs_std`; a candidate is installed by its
exact version, `cargo install harsh-lang@1.0.0-rc.2 --locked`, since a bare
`cargo install` never picks a pre-release.

**The number** (Claude, the user having left it to Claude): ChatGPT's
bundle named this candidate 1.0.1-rc.1, after the user's first request.
Its release would then have been 1.0.1 with no 1.0.0 before it, which
would puzzle every user, so it is 1.0.0-rc.2. 1.0.1-rc.1 was handed over,
never published, and is retired: it is never reused.

## 1.0.0-rc.3 (2026-12-07): what the second candidate's review found

ChatGPT reviewed 1.0.0-rc.2 without a patch this time. Claude reproduced all
seven findings on rc.2, then fixed each with a test that fails on rc.2's
answer.

**A requirement `hrs` cannot meet is refused, not ignored.** `hrs_std` is
folded into the crate, so cargo never reads its requirement in `Hrs.toml`;
`hrs` must. It reads every requirement for the standard distribution with
Cargo's own rules, pre-releases included, so a requirement cargo would
accept is accepted (`"*"`, `">=0.1, <0.2"`) and one the shipped crate cannot
meet is refused, naming both versions. Only the dependency tables count, as
for cargo; a `path` entry is the user's own crate and is not checked.

**A command line cargo would refuse is refused first.** A flag without its
value, a second project name and a package name cargo refuses exit 2 before
anything is written. The package name is the path's last part only; the
directories above it may be named anything, spaces included.

**The formatter's promise says what is tested** (option A of the review).
`hrs fmt` never changes the Rust a file transpiles to, and it is idempotent.
It may add or drop layout separators in the Harsh, a field's comma and a
declaration's `\`, when it moves a form between one line and several. The
earlier wording, "never adds, removes or changes a token", was wider than
the test and than the formatter's own documented behaviour.

**A round trip is checked as a project, not as a file.** Each returned file
is type-checked in a tree of returned files, under its canonical name, so
its `mod` declarations reach returned siblings. A negative control (the
Book's garden, its returned leaf renamed) must fail, or the check fails.

## 1.0.0-rc.4 (2026-12-07): Rust's and Cargo's rules are theirs

ChatGPT's review of 1.0.0-rc.3 found three faults with one cause: Harsh kept
its own copy of a rule that Rust or Cargo defines, and the copy was wrong.
A list of "standard" macro names, a version grammar, a package-name check.

**The principle for 1.x** (proposed by ChatGPT, agreed by the user and
Claude). Where `hrs-from` translates Rust and cannot be sure what a piece
means, it keeps the information. Where Harsh applies a rule Rust or Cargo
defines, it uses their implementation (`semver`, `unicode-ident`, as
`toml_edit` for TOML in 0.14). Where no implementation can be reused, it is
tested against the real tool, as the round trip is against rustc and the
package names were against `cargo new`.

**The converter does not guess which macro a name means** (the user's rule
of long standing: Harsh does not guess a programmer's intent with macros; it
gives the tools to express it). A trailing comma in Rust's arguments always
keeps the brace form, `vec! {1, 2,}`. There is no list of names exempted,
and none will be added: a local or imported macro can share any name.

**The transpiler never adds or removes a trailing comma in a macro's
arguments** (the user, 7 December). `vec! 1 2 3` is always `vec!(1, 2, 3)`:
the macro sees exactly what is written, and a programmer who wants the comma
writes the brace form.

**Names follow `cargo new`**: refused where it refuses, accepted with its
warning where it warns, `café` included (the user: Harsh matches Cargo
rather than being stricter).

