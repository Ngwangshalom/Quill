# Contributing to Quill

Thanks for wanting to help build Quill! This guide gets you from zero to your first pull request.

Every kind of help counts:

- **Code:** new language features, better errors, faster runtime.
- **Language design:** opinions on syntax and behaviour while the design is still flexible. Open an [issue](../../issues/new?template=feature_request.md).
- **Examples and docs:** small `.quill` programs, clearer explanations, fixed typos.
- **Bug reports:** especially confusing error messages. If an error didn't help you, that's a bug.

## Getting started

You need Rust (stable). Install it from [rustup.rs](https://rustup.rs), then:

```bash
git clone https://github.com/<your-username>/quill.git
cd quill
cargo test                   # everything should pass
cargo run -- run hello.quill    # runs the example program
```

Useful commands while you work:

| Command | What it does |
|---|---|
| `cargo run -- run FILE.quill` | Run a Quill program |
| `cargo run -- check FILE.quill` | Find problems without running |
| `cargo run -- test` | Run every `check` and doc example in the folder |
| `cargo run -- test FILE.quill` | Run one file and count executed checks and doc examples |
| `cargo run -- tokens FILE.quill` | See how the lexer read a file |
| `cargo run -- explain FILE.quill:N` | See how Quill understood line N |

## How Quill is built

The [language specification](docs/spec.md) defines what Quill does today, and the [README](README.md) shows the full design. A change to how the language behaves should update the spec too. The implementation is a pipeline, one module per stage:

```
source (.quill) → lexer → parser → checker → compiler → VM
```

| File | Job |
|---|---|
| `src/lexer.rs` | Turns text into tokens (`say`, `"text"`, `42`, `=`, ...), each with a line and column |
| `src/parser.rs` | Turns tokens into statements (`say x`, `x = 5`, `check a == b`) |
| `src/checker.rs` | Finds mistakes before anything runs: unknown names, values created twice, ... |
| `src/compiler.rs` | Turns checked statements into bytecode instructions |
| `src/vm.rs` | Runs the bytecode |
| `src/early.rs` | Tries calls made of written values before the program runs, to find broken contracts |
| `src/value.rs` | The values programs work with at runtime |
| `src/native.rs` | Quill's own functions (`read_file`, `fetch`, `query`, ...) and the permits that guard them |
| `src/database.rs` | `bring db`: SQLite (`rusqlite`) and PostgreSQL (`postgres`), same `query` / `change`, values bound by `:name` |
| `src/diagnostic.rs` | The shared error type and the README-style error format |
| `src/explain.rs` | `quill explain` |
| `src/layout.rs` | `quill format`. It works on tokens: when the language gains a symbol, decide there where its spaces go |
| `src/look.rs` | What an editor shows about a name, and where it was made. The checker notes each name it reads; when the language gains a new way to make or read one, note it there too |
| `editors/` | How editors know `.quill` files: Quill's colors, the feather, and `quill lsp` for underlines, tidying on save, and what a name is. Cursor and VS Code live in `editors/vscode` and are copied in the first time Quill runs. Each kind of word has its own color. When the language gains a function, keyword, operator, or other word, update the grammar and colors there, and in the Vim, Emacs, and Sublime files, in the same change. Use the reserved color from the book. Color a word only once the language actually has it |
| `src/lib.rs` | Connects the stages together |
| `src/main.rs` | The `quill` command line tool |
| `tests/cli.rs` | End-to-end tests that run the real `quill` binary |
| `tests/programs/` | Small `.quill` programs used by those tests |
| `tests/layout.rs` | Formats every program in the repository and checks that it still means the same |
| `tests/book.rs` | Runs every example in the book |
| `templates/` | The projects `quill new` starts from, one folder each, plus `QUILL.md`, the tour every project gets. They are built into `quill` by `src/templates.rs`. A new file in a template is listed there too. `tests/cli.rs` makes every template and checks and tests it, so a language change that breaks one shows up in `cargo test` |
| `book/theme/quill-highlight.js` | Colors the book's Quill examples like the editors. It follows the grammar in `editors/vscode`, so change both together |
| `docs/spec.md` | The language specification |
| `book/src/` | The Quill book, one Markdown file per chapter |

### Adding a feature: the usual path

Most features touch several stages, in pipeline order. Say you are adding `**` for powers (`2 ** 3` is 8):

1. **Lexer:** add a `StarStar` variant to `TokenKind`, give it a `Display` arm, and recognise `**` in `Lexer::run` (look at how `<=` is read).
2. **Parser:** add `Arithmetic::Power` and parse `a ** b` in its own precedence level, tighter than `*`.
3. **Checker:** both sides must be numbers; `Checker::arithmetic` already explains mistakes for the other operators.
4. **Compiler:** emit a new `Op::Power`.
5. **VM:** execute `Op::Power` with a new `Decimal` method that reports overflow instead of panicking.
6. **Tests:** at every step (see below).

You don't have to do it all in one pull request. A lexer-only PR with tests is a fine first step.

## The rules

These are what reviewers look for.

### 1. Errors must teach

Every error message says **what** went wrong, **why**, and, when possible, **how to fix it**. Build errors with `Diagnostic`:

```rust
Diagnostic::new(
    token.span(),
    "say needs something to say.\n\
     Put text, a number or the name of a value after it.",
)
.suggest("say \"Hello, World!\"")
```

which the user sees as:

```
Problem on line 3 of shop.quill:

    say
    ^^^
say needs something to say.
Put text, a number or the name of a value after it.

Did you mean:  say "Hello, World!"
```

Write messages for a beginner: plain words, no compiler jargon ("token", "AST", "lvalue").

### 2. Never panic on user code

Bad code must produce a `Diagnostic`, never a crash. No `unwrap()`, `expect()` or unchecked indexing on anything that comes from user input. If something "can't happen", return an error anyway. The VM's `internal(...)` helper shows how. A panic in Quill is always a bug worth reporting.

### 3. Every feature gets tests

- **Unit tests** go at the bottom of the module you changed, in its `mod tests`. Test both what works *and* each error: its line, column and suggestion.
- **End-to-end tests** go in `tests/cli.rs`. They run the real `quill` binary on a file in `tests/programs/` and compare the exact output.

### 4. Every change is documented in the book

[The Quill book](book/src/SUMMARY.md) teaches the language to newcomers, and it grows with Quill. Any change people can see (new syntax, changed behaviour, a new error message or command) updates the documentation **in the same pull request**:

- **The book** (`book/src/`): update the chapter that teaches it, or add a new chapter and list it in `book/src/SUMMARY.md`. Write for someone new to programming: explain the idea, show small examples and the common mistakes, and end with a "Try it" section.
- **The specification** (`docs/spec.md`): the precise rules. It appears in the book as Appendix B.
- **The version history** (`book/src/appendix-version-history.md`): add a line under "Unreleased".
- **The README, this guide and `quill help`**, wherever they mention the feature.

Every example in the book is run by `cargo test`, so the book can't go out of date:

````markdown
```quill
say 1 + 2          -- must run without problems
```

```output
3
```

```quill,error
say 1 + "2"        -- must stop with a problem
```

```quill,ignore
fn double(n: Int) -> Int   -- a planned feature: not run
```
````

A ```` ```quill,part,file=billing.quill ```` block isn't run. It is written next to every later example in the same chapter, so those examples can `bring billing`.

An `output` block right after an example must match exactly what Quill prints. Add `file=shop.quill` (as in ```` ```quill,error,file=shop.quill ````) to choose the file name an error mentions. After a change that intentionally changes output, refresh the output blocks with `QUILL_BLESS=1 cargo test --test book`, and read the diff to make sure the book still says what you mean.

The published book is at <https://ngwangshalom.github.io/Quill/>. `.github/workflows/book.yml` tests and publishes it again after every push to `main` that changes the book or the spec.

To read the book as a website while you write, install [mdBook](https://rust-lang.github.io/mdBook/) and run:

```bash
cargo install mdbook
mdbook serve book --open
```

### 5. Small, working steps

Each pull request should do one thing, and the code must pass all checks after it:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

GitHub runs these automatically on every pull request.

## Making a pull request

1. Fork the repository and create a branch: `git checkout -b add-plus-operator`.
2. Make your change with tests, and document it in the book (rule 4).
3. Run `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.
4. Open a pull request that says what it does and why. Fill in the checklist in the template.
5. A maintainer reviews it. Expect friendly questions: they're about the code, never about you.

**Changing the language itself** (new syntax, changed behaviour)? Open an issue first, so we agree on the design before you write code. That saves you from rewriting work.

## Fuzzing

Fuzzing feeds Quill endless broken input to find mistakes nobody thought of. Run it after changing the lexer, the parser, the VM, numbers, JSON or the web server:

```sh
fuzz/run.sh program 60
```

That runs one target for 60 seconds. The targets are `program` (any text through every stage), `json`, `numbers` (checked against exact fractions) and `web`. It works with stable Rust and needs a C++ compiler. When it finds something, it stops and saves the input in `fuzz/artifacts`. Turn that input into an ordinary test with the fix.

`python3 fuzz/tools/outside.py target/release/quill /tmp/quill-outside` sends broken requests and editor messages to a real Quill.

## Rebuilding the playground

The browser playground runs a copy of Quill in `playground/pkg`. Rebuild it when the language changes, so it matches the book:

```sh
RUSTFLAGS="-C link-arg=-zstack-size=8388608" cargo build --release --lib \
  --target wasm32-unknown-unknown --no-default-features
wasm-bindgen --target web --out-dir playground/pkg \
  target/wasm32-unknown-unknown/release/quill.wasm
```

It needs `rustup target add wasm32-unknown-unknown` and the `wasm-bindgen` tool, in the version that `Cargo.lock` names.

## Adding a playground example

The examples page is made from the `EXAMPLES` list in `playground/index.html`. Add an entry there and it gets its card; nothing else has to change. Put it with the others of its `group`, in the order a learner should meet it. `word` is the key word on the card, `kind` that word's color, and `tip` a small change to try. `cargo test --lib playground` runs every example.

## Good first issues

Look for the [`good first issue`](../../labels/good%20first%20issue) label. Some ideas that fit well:

- **Number separators:** let `1_000_000` be written for readability (lexer only).
- **Comparing text:** let `<` and `>` put text in alphabetical order (checker and VM).
- **`var` that never changes:** warn when a value is marked `var` but never changed with `set` (checker only).
- **Better suggestions:** find an error message that confused you and improve it.
- **Example programs:** add small, well-commented `.quill` files.
- **Editor coloring:** when a function or other syntax lands, paint it with the color reserved for it in the book, in `editors/vscode` and in the Vim, Emacs, and Sublime files.

The [Roadmap](README.md#roadmap) in the README lists the bigger milestones.

## Code of Conduct

Everyone taking part in Quill must follow our [Code of Conduct](CODE_OF_CONDUCT.md). Be kind, assume good intent, and help newcomers.

## License

By contributing, you agree that your contributions are licensed under the [Apache License 2.0](LICENSE), the same license as Quill.
