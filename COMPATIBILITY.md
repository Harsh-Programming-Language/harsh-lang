# What Harsh 1.x promises

From 1.0.0 on, Harsh follows semantic versioning. This page says what a
1.x release keeps, what it may change, and how a form leaves the language.
It covers `harsh-lang` (the commands `hrs`, `hrs-from`, `hrs-remap` and
`hrs-lsp`) and Harsh's standard distribution (`hrs_std`, `hrs_proc_macro`,
`hrs_quote`, `hrs_syn`), which ship inside it.

The release candidates, 1.0.0-rc.1 onward, are held to this page already. A
fault a candidate's review finds is fixed in the next candidate, not
promised away.

## What every 1.x keeps

**Programs.** A program that 1.0 transpiles is transpiled by every 1.x, and
the Rust it gets behaves the same. Only the behaviour is promised, not the
text: see "What may change" below.

**Refusals only where the program was already wrong.** A 1.x release may
refuse a program 1.0 accepted only when 1.0's output was wrong for it: when
rustc refused the Rust, or when the Rust did something else than the rules
of `docs/SPEC.md` say. The message names the line and the form to write
instead. Example: in a file that both the library and a binary declare, a
pipe that needs different Rust in the two crates is refused (0.14.2); one
generated file could only ever be right for one of them.

**New syntax only in a minor release**, and only with a ruling that names
the problem it solves (`docs/DECISIONS.md`). Accepting a form 1.0 refused is
a new form, so it is made the same way, never in a patch release.

**The commands.** Every command and option of `hrs`, `hrs-from`, `hrs-remap`
and `hrs-lsp` in 1.0 keeps working and keeps its meaning. Exit statuses
keep their convention: 0 for success, 1 for a failure of the work (a
transpile error, a failed cargo, a file that drifted), 2 for a usage error.

**Projects.** A 1.0 project keeps building: `Cargo.toml`, `Hrs.toml`, the
Harsh sources under `src/`, and what `hrs` writes to `export/`. `Hrs.toml`
keeps the keys it has in 1.0.

**The distribution crates** follow semantic versioning on their own
numbers. A 1.x `hrs` ships versions that a 1.0 project's `Hrs.toml`
requirements still accept.

## What may change in a 1.x

- **The text of the generated Rust**: its layout, the names of the
  temporaries it introduces (`__hrs1`), and where it puts parentheses.
  Only its behaviour is promised. Don't edit `export/`: `hrs` rewrites it.
- **Messages**: their wording, their spans and their hints. A refusal stays
  a refusal, but what it says may improve.
- **`hrs fmt`'s layout.** A minor release may lay a file out differently
  (run `hrs fmt` once after upgrading). It never changes the Rust a file
  transpiles to, and it stays idempotent; both are tested over the whole
  corpus, the Rust compared token by token (comments, and a comma just
  before `}` or `]`, aside). In the Harsh, only layout separators may come
  or go: a field's comma and a declaration's `\` when it moves a form
  between one line and several.
- **`hrs-from`'s Harsh**: the converter may write a program another way, as
  long as the result transpiles back to the same Rust (the release check
  converts every successful corpus input back, then type-checks both Rust files
  wherever the original type-checks independently. Focused tests also compare
  results of executing both programs).
- **The `harsh_lang` library's Rust API.** It serves the commands and the
  distribution crates, which move with it. Programs written in Harsh never
  depend on it.
- **What is under `.hrs/`**: stamps, maps, caches. `hrs` rebuilds them.
- **The language server's features**, within the Language Server Protocol.

## How a form leaves the language

A form is removed only in a major release, 2.0 or later, and never without
warning:

1. A minor release deprecates it. `hrs check` and `hrs watch` then warn
   wherever it appears and name the replacement, and the changelog and
   `docs/DECISIONS.md` say why.
2. Where the replacement means exactly the same, `hrs fmt` or `hrs-from`
   writes it for you; where it doesn't, the warning says what to check.
3. The next major release refuses the form, with a message naming the
   replacement.

## The minimum Rust and the platforms

- **Minimum Rust: 1.85** (since 0.14, for the TOML parser). A minor release
  may raise it; the changelog says so first. A patch release never does.
- **Tested on**: macOS on Apple Silicon and Linux on x86-64. No release has
  been tested on Windows.

## What a pipe can know: the arity limits

Partial application depends on how many parameters a function takes, and
Harsh reads that from the Harsh sources it transpiles. Where it cannot know,
it writes an ordinary call with the arguments given, and rustc then
reports a missing argument. Pass the arguments, or write the closure,
`|y| f x y`. These limits are part of 1.x; lifting one in a minor release
changes no program that builds today.

- **Functions outside the project** (dependencies, `std`) are unknown.
- **Modules Harsh does not follow**: those under a custom target path
  (`[lib] path = …`, `[[bin]] path = …`), those given a `#[path]`, and those
  a macro declares. Such a file is read by its place under `src/`.
- **A function reached by an explicit path** (`a.b.f`) is not checked for
  visibility by Harsh; rustc reports a private one (the user's ruling,
  6 December 2026).
- **A pipe as a closure's whole body** is refused: write `|x| (2 |> f)`, not
  `|x| 2 |> f` (the user's ruling, 6 December 2026).
- **A file that the library and a binary both declare** gets one Rust file,
  so each pipe in it must need the same Rust in both crates; `hrs` refuses
  one that doesn't (0.14.2).
