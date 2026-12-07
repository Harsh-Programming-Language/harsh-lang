# `hrs fmt` — design

Written before the code, as `docs/LSP.md` was. The formatter is the last tool; it is written once, against a language that has been used at length — the 205 Book snippets, the guide's snippets and the examples are its corpus, all hand-written, all green.

## What it is

`hrs fmt [path…]` rewrites `.hrs` files into the layout the guide's "Layout style" section prescribes, and nothing else. It is a *layout* formatter: it moves tokens between lines and columns. It does not rename, reorder, add or remove tokens, or change what the file means — the transpiled Rust before and after must be token-identical, and that is its first test.

## What it must not touch

- **Authoring.** Blank lines are the author's. `fmt` never inserts or removes one. Where a block begins and ends is visible from indentation; where a paragraph begins is the author's decision, and the Book shows what an author does with it.
- **Comments.** Every comment stays on the line it was on, at the end of the line it ended. A comment on its own line keeps its position among the statements and takes the indentation of the next statement.
- **Line breaks inside a continuation.** An author who broke a chain, a literal, or a signature across lines meant to. `fmt` keeps every physical break and fixes only the columns. (It may *add* breaks — a chain wider than the line goes vertical — but never joins lines the author broke.)
- **Rust's braces.** What is inside `{ … }` is Rust's and is left alone, byte for byte: macro bodies, `extern` blocks, struct literals, inline `{ a; b }` blocks.
- **Spelling.** `f (x)` and `f x` are both legal; `fmt` does not choose between them. Nor between `fn top &self:` and `fn top (&self):`, nor between an inline block and an indented one.

## What it does

Every rule below is already stated in the guide; `fmt` is their implementation. **Step 3 (done) is indentation only:** the formatter changes no token and no line break; it assigns a column to every physical line and re-emits. The rules, as they proved out against the whole corpus (the no-op test found where the guide's wording and the Book's practice disagreed, and the Book won each time):

1. **Indentation unit.** Four spaces. Tabs become spaces.
2. **Block bodies** indent one unit past **the physical line holding the construct that opened them** — `let guess = match n:` indents from `let`, `let sign =` / `if n > 0:` from the `if` line, `fn f (a: T)` / `[where …]:` from the `fn` line, a `=>` arm from itself. (`FMT.md` first said "the opener's own column when mid-line"; the Book indents from the line, everywhere.) One exception, decided for the editor and kept: a block opened inside a group on the same line as its `(` — the compact `<- map (|x|:` — indents from the construct after the `(`.
3. **Break after `=`** (step 4, done): `let row =` on its own line when what follows on the `=` line is a group left open past the line (`let row = [` → `let row =` / `[`; `let u = compute (1 + 1) (`; `let leaf = Rc.new (Node {`), or a chain that begins on the `=` line and continues for two or more links. A receiver with a single continuation link stays with its `=` (`let f = File.open "x"` / `<- expect …`), as the Book writes it four times. A block after `=` (`let guess = match n:`) is not broken: the Book keeps it. The moved part carries the rest of its logical line with it, so what is inside braces keeps its shape.
4. **Chains** (decided by the author from the corpus, with the widths measured): **a chain is a run of arrows each applied to the result of the one before** — `self <- width > other <- width` is two chains of one link, on two operands, and is left alone. **Three or more links: vertical**, every link after the first on its own line, whatever the length. **One or two links: one line**, unless the code of that line would pass **72 columns** (measured without a trailing comment; 80 is the terminal, 72 leaves room for an indent or a short note, and the author's `thread.spawn (…)` / `<- join$` / `<- unwrap$` at 79 stays vertical as he wanted); then every link stands alone. A chain that is the value of a `=` is measured on the line after the `=` first: `let statuses: Vec<Status> = (0u32..3) <- map Status.Value <- collect$` (74) becomes `let statuses: Vec<Status> =` / `(0u32..3) <- map … <- collect$` (49, horizontal); too long even there, it goes vertical under the receiver. A paren block's header counts its tail's links (`v <- iter$ <- map (` … `) <- collect$` is three). Joining never crosses a comment or a group that spans lines. **The receiver decides the vertical shape** (the author's algorithm, 2026-09-09; `LINK_ALIGN = 12`): links two-to-last go on their own lines; the first link stays on the receiver's line when its arrow sits within 12 columns of that line's start, and the links align under it; past that the receiver stands alone and every link, the first included, hangs one unit in. `receiver <- very_long_method_name` / `<- …` aligned; `very_long_receiver_name` / `<- very_long_method_name` / `<- …` hanging. What alignment costs is the arrow column, so the receiver's width is the whole test — his words: "it's the receiver length that decides everything". After a paren block's `)` the chain resumes at that column. Pinned in `tests/fmt.rs::the_receiver_decides`; six corpus files moved. **Recursive** (2026-09-10): a chain inside an argument is judged by the same count from its own receiver (`map (|x| x <- a$` / `<- b$` aligned under the inner arrow), and a paren block's tail continues its header's chain -- `)` / `<- fallback` / `<- with_state` go vertical when the whole is three links. Pinned in `chains_recurse_and_tails_continue`.
4b. *(Superseded in 0.11.0: isolation parens are not call syntax, and a `(` never ends a line after its callee -- see "0.11.0" below.)* ~~A paren block's closure prototype on its own line.~~
5. **Bracket groups.** Anchor = the callee path before the bracket (over the complete groups of earlier arguments: `compute (1 + 1) (` anchors on `compute`; `m! [` on `m`; `$(` on `$`), else the bracket itself; `[where` always anchors on its `[`. *(0.11.0: a closer no longer takes a line of its own -- it ends the last item's or the body's line; a tuple's or an array's opener goes with its first item. See "0.11.0" below.)*
6. **Closers** as in 5: joined to the line they end, `), ]` -- except after a line comment.
7. **Continuations** otherwise sit one unit past the statement's first line, and keep their relative nesting: a line the author indented past the previous continuation goes one unit past it (`where` / its bounds; multi-argument calls).
8. **Braces are Rust's**, and a macro's brace body is the macro's: it is set aside before formatting and put back where its call now stands, its text unchanged; the formatter may move the call, and the body's lines move with the call's line by as many columns, never what is inside them. (Until 0.8.1 a file whose layout added or removed a line kept its layout as written, its holes only formatted: a file of `rsx!` views never took the layout.)
9. **Trailing whitespace** removed; one newline at end of file.

Nothing here changes a token, so rule 0 — same Rust out — is checkable after every rule, and is (`tests/fmt.rs`). **It is also enforced at run time:** `fmt::format` transpiles its input and its output and compares the tokens; if they differ, or the output no longer transpiles, the file is returned unchanged. A formatter that reads structure from indentation can misread a shape it has not met (a paren block inside a paren block with markup inside was the first), and when it does, leaving the file alone is the only right answer. `hrs fmt --check` fails on such a file (since 0.7.0), naming it, so CI does not pass a file the formatter could not read.

## Architecture

The layout tree (`layout::build`) discards too much: pipes are rewritten before it exists, comments are split off, blank lines collapse to a count, inline and indented blocks are indistinguishable. The formatter needs a **lossless line model**, not a new parser:

- `lex::lex` — tokens with byte spans (already lossless).
- `layout::lines()` — `physical_lines` + `logical_lines`, the never-failing part (already what `columns.rs` uses). A logical line knows its physical lines, its indent, its comments, its blank lines before, whether it opens a block, whether it is a tail.
- **New: `fmt.rs`** builds a `Doc` — a tree of blocks whose leaves are logical lines with their physical breaks — from `lines()`, then assigns a column to every physical line by rules 2–7, then re-emits tokens with the original inter-token whitespace within a physical line and the computed indentation at its start.
- `columns.rs` already answers "where may a physical line start" for the editor; `fmt` reuses `anchor_col`, `innermost_open`, the chain-arrow rule and the closer rule. The formatter is `columns()` applied to every line at once, plus the chain and break-after-`=` decisions that need the whole statement.

Validation: for every file, `transpile(fmt(src))` must be token-identical to `transpile(src)`; `fmt(fmt(src)) == fmt(src)` (idempotent); and over the corpus, `fmt(src) == src` for every file already in the recommended layout — the no-op test, which is the Book. A `--check` flag exits nonzero when a file would change, for CI.

## Decisions for the author, before code

1. **May `fmt` insert pipes?** (`f (g x)` → `x |> g |> f`.) Recommendation: **no** in `fmt`; yes as an option of `hrs-from`, where there is no author intent to preserve. A formatter that rewrites expressions is a refactoring tool. **Decided: no.**
2. **May `fmt` expand an inline block to the indented form**, or collapse one? Recommendation: **no**. Both are legal spellings; the choice is the author's. `fmt` only fixes an inline block's *columns* if it spans lines (it cannot). **Decided: no.**
3. **Config file or one fixed style?** Recommendation: **one fixed style**, no options, like `gofmt`. The unit is 4, the width is 100, and `[where …]` goes on its own line. A language this small gains more from every file looking the same than from a knob. **Decided: one fixed style.**

4. **Inline blocks inside parentheses** — `map (|p|: if c: a else: b)` does not work today, because the layout treats the inside of a group as token soup until the matching `)`. That is a *layout* change, not a formatter one, and it is the first step of the formatter session, before `fmt` fixes columns around a form that would change. **Decided, in the author's terms:**
   - **Parens isolate, or raise precedence. They neither open nor close anything.** A block opens where its opener says and ends where its own form says. A block owns no token outside the group that contains its opener — so when a `)` closes, every block opened inside it is over, not because the paren ended it but because there was nothing more for the block to hold. The boundary is a consequence, not a rule.
   - **In a prototype**, `fn f (a: T) (b: U) -> R:`, the colons inside the groups are annotations: the `fn` header is still open, it has not reached its own `:`. Same for `let x: T` and struct fields. This is already how the layout reasons (a `:` opens a block only after a block keyword or a closure prototype).
   - **A closure** is a prototype `|x|` followed by a body — a block in any of its forms, `:`, `do:` or `{ … }`, inline or indented — or an inline expression. A prototype without a body is an error or something else. `|x|:` and `|x| do:` both produce `|x| { … }`: `do:` produces exactly one pair of braces wherever it stands. With braces the body ends at the matching `}` and the `)` must follow; with `:` or `do:` the body runs to the end of the tokens it can own — the line, or sooner the `)` of its group: `(|p|: if c: a else: b)` → `(|p| { if c { a } else { b } })`; line-final `:` inside `(` with the body beneath and `)` as the tail is the paren block that exists today, now a case of the same statement.
   - **Lines inside an open group** follow the layout's column rules as everywhere: a deeper line is a continuation, the `)` at the opener's column is the tail, anything else is an error. This is the strict half and may flag Book snippets with Rust-style aligned argument lists; each is a snippet to reindent or a rule to sharpen, and the harness lists them.
   - `[ … ]` and `{ … }` stay Rust's. Tuples and patterns are unaffected. First case to test: a closure with both colons, `(|p: &i32|: *p + 1)`.
   - See `docs/GOVERNANCE.md`: a spelling is rejected for consistency or because it would otherwise compile to something else, and what rustc rejects is left to rustc.

## Order of work

1. Decisions above recorded here. **Done.**
2. Decision 4: parens transparent to layout. **Done** — implemented, corpus clean under the strict rule with nothing flagged, pinned by `blocks_inside_groups`; a pre-existing bug fixed on the way (`fold 0 (|acc, x|:` emitted `fold(0) (…)`).
3. `fmt.rs`, indentation only, with the three validations in `tests/fmt.rs` over the whole corpus. **Done.** The no-op test flagged 24 files at first; the diffs were read one by one: seven were the formatter's own bugs (`else` after a break-after-`=` `if`; `[where` anchoring on the type before it; `use` read as a callee; the chain column after a paren block's `)`; `where` bounds flattened; `$(` as an anchor; the pipes' synthetic positions), the rest were the guide's wording losing to the Book's practice (rules 2, 4, 5 above). Twelve corpus files were then brought in line — six Book files by hand into the preferred `let row =` / `vec! [` form, six example files by `hrs fmt` itself — and the corpus is a no-op.
4. Re-breaking. **Done** as `fmt::rebreak`, a pass before indentation: after `=` before a multi-line group or a chain; a paren block's prototype onto its own line; and the chain rule — three or more links vertical, one or two on one line within 72 columns (joining short vertical chains, splitting long or long-enough ones). Every shape is pinned in `tests/fmt.rs::fmt_shapes`.
5. `hrs fmt` and `--check` in the driver. **Done.** `hrs-from` pipes through `fmt`. **Done.**
6. Format on save: `textDocument/formatting` in `hrs-lsp`, one whole-document edit. **Done**, pinned in `tests/lsp.rs`; VSCode and Zed use it with their own format-on-save setting.

## Breaking long lines -- built (2026-09-29)

The user's handwriting rules (the guide, *Layout style*, *Breaking long
lines*), as far as a tool can apply them. What is counted, the formatter does;
what asks for judgment, it does cautiously or leaves to the author.

- **Chains of three links or more** go vertical, whatever their width (this
  was already so; the old note that chains are never split by length is
  superseded).
- **Inline lists of three items or more** -- a literal, an inline `struct` or
  `enum`, an inline `match` -- go one item per line, one unit past their head,
  the commas dropped. A declaration also drops its `\` (a declaration takes no
  mark with its body beneath); a literal and a `match` keep theirs. Only a
  list at its line's start or right after a binding's `=`, and only a line
  with a single `\`: a literal inside a literal is the author's.
- **`if` chains of three clauses or more** (`if a: x else: if b: y else: z`)
  go on several lines, each `else` under its `if`. Only an `if` that starts
  its line: as a `let`'s value it takes `do:`, which changes the Rust, so it
  is the author's.
- **Calls** go vertical when the line passes `CHAIN_WIDTH` *and* an argument
  is `LONG_ARG` (20) columns or wider -- long arguments, not many; a string
  counts only when it is `CHAIN_WIDTH / 2` or wider (0.11.0: a sentence, not
  a template of `{}`). A call after `=>`, `=` or a block's `:`
  first moves to a fresh line one unit in, and its arguments go beneath only
  if it is still too long; a call anywhere else not at its line's start
  (inside another group, after an operator) is left as written -- the
  formatter never aligns arguments far to the right.
- Rule 0 compares the Rust modulo one equivalence: an arm whose body is a
  block holding a single expression equals the arm written bare (`p => { e }`
  and `p => e,`), since an arm body moved beneath its `=>` is written as a
  block.
- *(0.11.0: superseded by rule 4 below.)* **An inline `if c: a else: b` was
  the author's line** (0.8.1): nothing in it was broken. A value moved after its `:` would leave `else:` behind it, which
  is not Harsh, and a chain broken at its `<-` would put the condition and the
  two values on one column. Too long, it is the author's to write as a block
  `if`, each value beneath its branch.
- **Measured where it will stand** (0.8.1): a chain in a binding's value is
  measured after its `=` when the value moves there, a chain or a call in the
  item of a literal going vertical is left for the item's own line, and a
  call's arguments listed inside a block that moved take the block's new
  column.
- **A literal passed as an argument** (the user's ruling, 2026-10-13, 0.8.4;
  *0.11.0: the `)` now ends the last field's line, `title = .. "Review")`,
  and the `(` goes down only when that gains two units or more*):
  with its fields beneath, they stand one unit past the literal's name and
  its `)` under its `(` -- far to the right, but clear:

  ```rust harsh
  cards <- push (Card\
                     id = 2
                     title = String.from "Review"
                )
  ```

  When the fields would pass `CHAIN_WIDTH` there, the `(` goes beneath the
  callee, one unit past it, the literal with it; when even that is too far
  and the callee follows a long receiver, the link goes to its own line
  first, one unit past the receiver:

  ```rust harsh
  cards <- very_long_method_called_push
               (Card\
                    id = 2
                    title = String.from "Review"
               )

  very_extremely_long_struct_called_cards
      <- very_extremely_long_method_called_push
             (Card\
                  id = 2
                  title = String.from "Review"
             )
  ```

  Two rules met there before: a literal's body one unit past its statement,
  a group's `)` under its callee, which left the `)` stranded. Pinned in
  `tests/shopbill.rs`.
- **One run is enough** (0.8.1): `hrs fmt` repeats its passes until the text
  stops changing (four at most), each pass checked by Rule 0 against the one
  before, so a second run changes nothing. A layout one pass sets -- a
  closure's body under its `(` -- can make a line the pass measured short a
  long one; the next pass sees it.

## 0.11.0 -- built (2026-11-29 and 30, CarLab's issues and the recursion check)

Every rule applies wherever its construct stands -- at a statement's
start, after `=`, `=>`, `return` or `break`, inside a group, nested in
another -- and the formatter was checked on ten programs nesting every shape
(the recursion check).

- **`else` under its `if`.** `hrs check` and `hrs build` refuse an `else`
  anywhere else; `hrs fmt` moves it (it reads the old placement through
  `layout::with_legacy`). A block value after `=` or `=>` starts its own
  line, one unit in; after `return` or `break` it stays on their line (the
  ruling of 2026-12-01, below).
- **Rule 4: an inline `if` too long** goes on two lines, `if c: a` /
  `else: b`, the `else` under the `if`; an `if` value goes on its own line
  first; when the two lines are still too long, the block form.
- **Isolation parens belong to their argument.** A `(` never ends a line
  after its callee; a long argument sends its `(` down with it, one unit
  past the callee (only when that gains two units or more). A multi-line
  argument's `)` ends its last line; a block inside a group has its body one
  unit past its own header (`|x|`, `move ||`).
- **Tuples, arrays, `use` groups** with a space inside; a long one one item
  per line, opener with the first, closer ending the last; a `use` group
  folds under its path's first dot.
- **Too long, wherever it stands:** a one-line tuple or array in value
  position goes one item per line; an isolated literal goes one field per
  line past its name; an arm's value goes to a fresh line one unit in; a
  long call puts every argument beneath it, one unit in, the first too.
- **A literal inside an array or a tuple is isolated.** Unisolated, it is a
  syntax error for every tool; `hrs fmt` reports it and leaves the file.
- **`hrs fmt --diff`** shows the changes, line by line; `hrs fmt` never
  stops to ask. A file with an error is reported, counted, and makes
  `hrs fmt` exit 1.
- Rule 0 compares the Rust modulo two more equivalences: an arm written bare
  or as a one-expression block (as before), and a comma before `}` or `]`.

## Arguments beneath the callee -- built (2026-09-10)

**The rule (the author's, parallel to the chain rule):** (1) a call's arguments stay on the callee's line when the whole line fits within `CHAIN_WIDTH` and no argument is a block; (2) otherwise every argument takes its own line, one unit past the callee's start -- all or none, never a staircase; (3) recursive -- a call or a chain inside an argument is judged by the same rules from where it now stands (an inner application is measured from its new column, not its old); (4) a block argument is `(do:` with the body one unit past the `(` and the `)` under it, and the converter writes that form for a multi-statement block argument. One argument stays with its callee (nothing to list); a lone `(|x|:` keeps the paren block's own shape; a `=` ends its line when its value goes vertical. Built in `fmt::rebreak` (`argument_heads` from the juxtaposition fixups, `extent_end`, `moved`) and `plan` (an argument first on its line: one unit past its callee). 37 corpus files moved, mostly long `println!` lines. Pinned in `arguments_beneath_the_callee`. Also: **a chain of one link is never broken nor moved, whatever its length** (rule 1 of the chain algorithm, now literal), and the re-break's shifts no longer compound when several breaks land on one line. **Its arguments follow this rule** (the user's ruling, 2026-10-12, Docreview's H9): when long arguments take the line past `CHAIN_WIDTH`, the chain moves after its `=` and its arguments go beneath the method, one unit past it -- moved and listed together, never moved alone; with no argument, nothing moves. Pinned in `tests/rulings_0_7_4.rs`.

## Earlier notes (2026-09-07), superseded by the section above

**Arguments listed beneath the callee.** When a call's arguments do not fit
its line, each argument takes its own line beneath the callee, one unit in.
A continuation, never a block: the callee's line ends in an argument or the
callee itself, not in `:` or `do:`, so nothing can mistake it for one.
Combined with the chain rule: a link goes vertical, and if its arguments
still pass the width, they go vertical under it.

```rust harsh
let app =
    Router.new$
        <- leptos_routes
               (&leptos_options)
               routes
               ({let leptos_options = leptos_options <- clone$; move || shell (leptos_options <- clone$)})
        <- fallback (leptos_axum.file_and_error_handler shell)
        <- with_state leptos_options
```

rather than the one long link line the converter writes today. The layout
reads this form already (deeper lines continue the statement); the formatter
and `hrs-from` have to produce it. The width is the chain's, 72 columns of
code. The author's words: "when the multiple arguments become too long together
on one line, we can list them on lines below the function binding."

**A block-bodied argument beneath its callee** (same rule, same session).
When the argument is a paren block, the callee ends its line, the block's
`(||:` sits one unit in beneath it, its body and `)` under that, and the
chain resumes under the first arrow:

```rust harsh
pub fn tips$ -> &'static [Tip]:
    TIPS <- get_or_init
                (||:
                    let parsed: TipFile = …
                    parsed <- tip
                )
         <- …
```

rather than `TIPS <- get_or_init (||:` with the `)` at the statement's column
and the next link beneath it, which the converter writes today.

**Converter spacing:** `#[ derive Deserialize]` — a space after `#[` and none
before `]`. Either `#[derive Deserialize]` or `#[ derive Deserialize ]`, never
one side. A converter bug; the transpiler and the editor take both.

**A chain of two links goes vertical when an argument carries a chain of
its own** (the author, 2026-09-07 evening). Three links are vertical by the
count rule already; this is the two-link case that fits on a line but
reads badly because the inner arrows compete with the outer ones:

```rust harsh
tips$ <- iter$                                 rather than
      <- find (|t| t <- slug == slug)          tips$ <- iter$ <- find (|t| t <- slug == slug)
```

The one-line form stays accepted; the formatter writes the vertical one. In
the author's words: "put in evidence the method call nested in the closure."

## 0.11.0 -- built (2026-12-01)

- **The value stays on the `return` or `break` line.** A chain's arrows go
  under its first arrow (`receiver_is_long` measures from the value, as after
  `=`), one unit past a long receiver (`kw_value_start`); a literal's fields
  one unit past its name; a block value's body relative to its own header
  (`opener_token`); an inline `if`'s `else` on the next line under its `if`,
  wherever the `if` stands. A bare `return` or `break` with a deeper line after
  it is a syntax error (`layout::check_continuations`), which `hrs fmt` reports
  and leaves.
- **Parentheses only group** (`juxt::whole_group`): the formatter reads the
  arguments the transpiler reads, so `g (a)..(b)` is one argument here too.
- **An operator spaced on one side only** (`x+ 1`, `a& b`) is refused since
  the rulings of 2026-12-03, so `hrs fmt` leaves such a file as written, as it
  does any file `hrs` refuses; respacing it would choose a meaning when a call
  is beside it (`f x+ 1`). `amp_layout`'s spacing of `a& b` now acts only on
  code that transpiles. An operator section, `||+ 1||`, is kept as written.
- Rule 0 holds as before; the corpus's formatted files did not change.

## 0.12.0 -- built (2026-12-02)

- **`hrs fmt` only formats** (the user's ruling): whitespace and layout,
  never a token added or removed. `ctor_bare` (`Some (&1)` to `Some &1`) and
  `empty_item_bodies` (a bare `impl` header given `\ ()`) are retired; the
  pipeline is `amp_layout(bracket_spaces(join_closers(..)))`. Collapsing
  `((x))` to `(x)` would be allowed and is not built.
- **The spaces beside `&` carry meaning** since 0.12.0 (`a &b` passes a
  reference): `amp_layout` tightens a reference after a non-operand,
  `= & x` to `= &x`, and spaces only a bit-and already tight before it,
  `a& b` to `a & b`; `a &b` is left as written.
- **Never respaced into a refused form**: operators keep the spacing they
  were written with, so `0..n-1` stays tight -- spaced, it would contradict
  precedence -- and a tight `<-` stays tight.
- **An operator spaced on one side only** (`x+ 1`, `a& b`) is refused since
  the rulings of 2026-12-03, so `hrs fmt` leaves such a file as written, as it
  does any file `hrs` refuses; respacing it would choose a meaning when a call
  is beside it (`f x+ 1`). `amp_layout`'s spacing of `a& b` now acts only on
  code that transpiles. An operator section, `||+ 1||`, is kept as written.
- Rule 0 holds as before; the corpus's formatted files did not change.
