<p align="center">
  <img src="assets/logo/quill-256.png" alt="Quill logo" width="128" height="128">
</p>

<h1 align="center">Quill</h1>

<p align="center">
  <strong>Write what you mean.</strong><br>
  Intent is clear, failures are explicit, and correctness is part of the code.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/status-pre--alpha-orange" alt="Status: pre-alpha">
  <img src="https://img.shields.io/badge/built%20with-Rust-b7410e" alt="Built with Rust">
  <img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0">
  <img src="https://img.shields.io/badge/PRs-welcome-brightgreen" alt="PRs welcome">
</p>

---

> ⚠️ **Quill is in early development.** The design is being written down, and the interpreter already runs a lot of it: values, exact arithmetic and money, `when`, loops, lists, records and types, functions, `maybe`, failures, contracts, tests, JSON, web requests and services, AI models, SQLite and PostgreSQL databases, and dates and times. Nothing here is ready for production yet. If you care about how a language should feel, this is the best moment to help shape it.

## Why Quill?

Quill is a programming language where intent is clear, failures are explicit, and correctness is part of the code. It is for backend engineering, financial software, automation, reliable business applications, and AI and machine learning. A beginner should be able to read it. The same care applies when a program asks a model: the answer may be missing, and the call may fail.

The syntax stays human-readable. `when`, `found`, `missing`, `fails`, `on`, and `check` are the words that give Quill its voice.

Quill can call web services and ask AI models, each behind a `permit`, serve its own routes with `bring web`, and keep its data with `bring db` (a SQLite file, or PostgreSQL behind the same `query` / `change` words). That is the path to a service you can deploy.

What works now:

- **Code reads like what it means.** Indentation-based, no semicolons, no braces.
- **Money is exact.** `100 USD + 50 USD` is `150 USD`. `0.1 + 0.2` is `0.3`. Dollars and euros cannot be added; `convert 100 USD to EUR at 0.92` changes one at the rate you write. `split 100 USD into 3` gives `33.34, 33.33, 33.33`, so no cent is lost, and `round total to cents` rounds the way banks do (`round half up` matches JavaScript when you need it to).
- **Ask for the data.** `sum fee of roster` adds each fee, and `sum of prices`, `average of prices`, `prices sorted` and `prices where it > 100` read a plain list. `get fee of roster` takes that field. `get place of desk.bookings` reads a field of a list on a record. `students where score >= 50` keeps only the records that match, and `sum fee of roster where paid == false` adds what is still owed. `count of students where paid == false` says how many still owe, `sum fee of orders by status` gives the total for each status, `first of students where id == 7` finds one (or `missing`), `average score of students` gives the class average, and `students sorted by highest score` ranks them. A missing amount is left out. `for` remains when each record needs its own step.
- **Text tools read like English.** `trim name`, `uppercase code`, `length of name`, `email contains "@"`, `code starts with "INV"`, `replace "-" with " " in code`, `split line by ","`, and `join names with ", "`.
- **Chance tools for draws and tokens.** `random 1..1000` draws a whole number, `pick from names` chooses one item, `hash secret` is SHA-256 as hex, and `seed 42` makes the draws the same every run so checks can use them.
- **Every case is handled.** `type Status is one of pending, paid, refunded` lists every value a status can be. `Status.payd` is a mistake before the program runs, and a `when status` that forgets `refunded` says so, so adding a choice later points to every place that needs it. JSON and databases keep a choice as its name, and reading one checks it.
- **Lists that grow.** `add item to orders` puts an item at the end of a `var` list, and `morning + evening` joins two lists.
- **Nothing is missing by surprise.** There is no `null`. A `maybe` says the value might be missing, and both cases have to be handled.
- **Data that lasts.** `bring db` keeps rows in a SQLite file, or in PostgreSQL when the first argument is a `postgres://` URL. `change(target, "insert ... values (:name, :fee)", booking)` saves a record, values never pasted into the SQL, and `query(...) as list of Booking` reads rows back and checks each one against the type. A busy store or a duplicate key is `DatabaseFailed`, which has to be handled. A `transaction "data/shop.db"` block keeps several changes together: they are all kept when the block ends, or all undone when one of them fails.
- **Dates and times that know where they are.** `today`, `now in "Asia/Dubai"`, `time "2026-12-05 20:00" in "Asia/Dubai"`, `show - 2 hours`, `today + 1 month`, and `days between today and show.date`. Every time zone is built in, and `QUILL_NOW` fixes the clock for tests.
- **Passwords kept safe.** `bring passwords` adds `hash_password`, which stores Argon2id with a fresh salt instead of the password, and `check_password` for signing in.
- **Sign-in that lasts.** `bring sessions` adds `issue_token()` and `bearer of request`, so a route can give a token once and read `Authorization: Bearer …` later. Store `hash token`, never the raw token.
- **Square roots and angles.** `bring math` adds `sqrt`, `sin`, `cos`, `atan2` and `radians`, for things like the kilometres between two map pins.
- **Ask a model, and trust the answer.** `ask "Rate this review: {text}" as Review` asks Claude, or any OpenAI-compatible model, and checks the answer against every rule of `Review`. A model that fails or breaks the rules is a failure the program handles.
- **Call other services.** `bring http`, then `fetch(url)` or `post(url, json(order))`. The host needs a `permit net`, and `NetworkDown` has to be handled.
- **JSON you can trust.** `body as Booking` reads JSON and checks every field and rule before the program uses it, or fails with `Invalid`. `json(booking)` writes it back.
- **Programs grow across files.** `bring billing` uses the functions and types written in billing.quill. A service can keep each part in its own folder, `bookings/types.quill`, `rules.quill` and `routes.quill`, brought into one server. A mistake in a brought file names that file.
- **Failures are part of the function.** `fails Declined` names the failure, `fail Declined` leaves with it, and the caller handles it with `on` (stop, or carry on with a value in its place) or passes it on with `try`. `fail Declined "the card has expired"` gives a reason that `on Declined why -> ...` reads, and Quill's own failures carry one too: `on Invalid why -> respond 400, why` tells the caller which field to fix.
- **Functions state their rules.** `require` says what a function needs and `ensure` says what it promises. `where 1..500` gives a parameter its range. A broken one stops the program and names the value that broke it, and `quill check` finds it first when the call's values are written in the code.
- **Errors teach.** Every error explains what went wrong, why, and how to fix it, in color in a terminal. `quill explain` shows how Quill read the code.
- **Tests live with the code.** `check` lines are tests, `check charge(0 USD) fails Declined` tests a failure, and examples in doc comments run as tests too.

None of these ideas is new on its own. Quill's goal is to make them work together, in one language a person can read and a team can trust.

## Install

**macOS and Linux:**

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/Ngwangshalom/Quill/releases/latest/download/quill-installer.sh | sh
```

**Windows (PowerShell):**

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/Ngwangshalom/Quill/releases/latest/download/quill-installer.ps1 | iex"
```

Or download a build for your system from the [Releases page](https://github.com/Ngwangshalom/Quill/releases). Then try it:

```bash
quill new hello
quill run hello/hello.quill
```

`quill new` asks what kind of program you want, and every template runs and passes its tests straight away. Name one to skip the menu, like `quill new orders backend`:

| For | Templates |
|---|---|
| Everything | `app` (a whole app: a backend, an AI assistant, exact money, data from a file, and tests) |
| Learning | `learn` (exercises to fix), `starter` (one file) |
| Backend work | `backend` (a service for web, desktop, and mobile apps), `integration` (call another service), `webhook` (receive notices) |
| AI | `ai` (ask a model, check its answer), `ai-backend` (a model behind a service) |
| Business and finance | `finance` (invoices with exact money), `banking` (accounts that can't go below zero) |
| Automation and general programs | `automation` (read a file, write a report), `library` (functions other programs bring in) |

Each project comes with a `README.md` and `QUILL.md`, a one-page tour of the language.

To update later, run `quill update` and choose a version with the arrow keys. Quill also tells you when a new version is out (set `QUILL_NO_UPDATE_CHECK=1` to turn that off).

Building from source needs [Rust](https://rustup.rs): `cargo install --git https://github.com/Ngwangshalom/Quill`

## Learn Quill

**[The Quill Programming Language](https://ngwangshalom.github.io/Quill/)** is a book that teaches Quill from the very beginning, for new and experienced programmers. It grows with the language, and every example in it is tested. Its source is in [book/src](book/src/SUMMARY.md).

The first time you run Quill, Cursor and VS Code get Quill's own colors, the feather on every `.quill` file, and underlines for mistakes, they tidy a file when you save it, and they show what a name is when you point at it. The feather is pale on a dark editor and deep blue on a light one. Each kind of word has its own color: `say` is nib orange `#F0A35E`, `when` is feather blue `#7EAEF5`, and `true` is green `#5ECA8C`. Vim, Emacs, and Sublime detect `.quill` files from [`editors`](editors). `quill lsp` sends the same mistakes to any editor. Set `QUILL_NO_EDITOR_SETUP=1` to leave Cursor and VS Code alone.

## A tour of Quill

### Hello, World

```quill
say "Hello, World!"
```

### Values and changes

`=` declares a value. Values can't change unless they're marked `var`, and changing one takes `set`, so every mutation is visible when you read the code.

```quill
name = "Amina"
var visits = 0

set visits = visits + 1
set name = "Omar"        -- error: name isn't marked var
set vistis = 2           -- error: no value called vistis (did you mean visits?)

var guests = list "Amina"
add "Kofi" to guests     -- a var list grows at the end
```

Text that contains a quote is wrapped in three quotes, so the quote inside needs no backslash:

```quill
quoted = """She said "hi"."""
```

### Working with text

```quill
typed = "  amina@school.org "
email = lowercase trim typed

when
  email contains "@" and email ends with ".org" -> say "A school address"
  else -> say "Check the address"

parts = split "Amina,80,paid" by ","
say join parts with " / "
say replace "-" with " " in "INV-2026-001"
```

That says `A school address`, `Amina / 80 / paid`, and `INV 2026 001`. `length of email` is `16`.

### Functions, `when` and tests

```quill
fn double(n: number) -> number
  return n * 2

say double(21)

fn greet(name: text)
  say "Hello, {name}"

greet("Amina")
```

A parameter's kind is `text`, `number`, `whole number`, `true/false`, `date`, `time`, a currency such as `USD`, a type of your own such as `Booking`, or `list of` or `maybe` one of those.

`when` follows one simple rule: matching on a fixed set of cases (like `maybe` or failures) must cover every case, and matching on numbers or text must end with `else`.

### No null: `maybe`

```quill
fn find_price(name: text) -> maybe number
  when
    name == "bread" -> return found 2.50
    else -> return missing

when find_price("bread")
  found price -> say price
  missing -> say "none"
```

Forget the `missing` branch and Quill refuses to run.

### Failures you can't ignore

```quill
fn charge(amount: USD) -> text
  fails Declined, NetworkDown

var receipt = charge(250 USD)
  on Declined -> say "Card declined"
  on NetworkDown -> say "Try again"
```

Inside a function that declares the same failures, `try` passes them upward explicitly:

```quill
fn checkout(amount: USD) -> text
  fails Declined, NetworkDown
  return try charge(amount)
```

A statement after `on`, like `say`, runs and then stops the program. A value takes the place of the call's answer, and the program carries on:

```quill
var receipt = charge(250 USD)
  on Declined -> "declined"
  on NetworkDown -> "try again"
```

`respond` arrives with the web module.

### `when` gives a value

```quill
label = when
  score >= 70 -> "A"
  score >= 50 -> "Pass"
  else -> "Fail"
```

The first true case gives the value. `else` is required, so there is always one.

### Constrained types and exact money

```quill
total = 100 USD + 50 USD
```

That is `150 USD`. `100 USD + 20 EUR` is a mistake: Quill will not mix currencies. `split`, `round`, `20% of fee` and `convert ... at RATE` keep money exact without hiding a cent. The currency itself is the kind: `amount: USD`. `amount: USD where 1 USD..10000 USD` also gives it a range.

### Asking for data

`sum` adds one field. `get` takes that field, including a field further in. `where` keeps only the records that match. `count of` says how many, `average` gives the typical amount, and `sorted by` puts the records in order. A missing amount is left out. `for` stays when each record needs its own step.

```quill
sisters = record name = "Nchang Sisters", fee = 80000 USD
brass = record name = "Bamenda Brass", fee = 150000 USD
roster = list sisters, brass

say sum fee of roster
say get fee of roster
say get name of roster where fee > 100000 USD
say count of roster
say average fee of roster
say get name of roster sorted by highest fee

up = record place = "Up Station", acts = list "Bamenda Brass", "Hilltop Duo"
old = record place = "Old Town", acts = list "Market Drums"
desk = record bookings = list up, old
say get place of desk.bookings
first = desk.bookings at 1
say first.acts

people = get name, fee of roster
person = people at 1
say person.name
```

`sum fee of roster` is `230000 USD`. `sum fees of school` is that one amount. `get fee of roster` is `80000 USD, 150000 USD`. `get name of roster where fee > 100000 USD` is `Bamenda Brass`, the records whose condition is true. `count of roster` is `2`, `average fee of roster` is `115000 USD`, and `get name of roster sorted by highest fee` is `Bamenda Brass, Nchang Sisters`. `get place of desk.bookings` is `Up Station, Old Town`. `first.acts` is `Bamenda Brass, Hilltop Duo`. `get name, fee of roster` keeps those two fields together, so `person.name` is `Nchang Sisters`.

### Contracts

A function states what it needs and what it promises. `require` is checked when the function is called. `ensure` is checked each time it gives back, and `result` is the value it gives back.

```quill
fn withdraw(balance: USD, amount: USD) -> USD
  require amount > 0 USD
  ensure result >= 0 USD
  fails InsufficientFunds
  when
    amount > balance -> fail InsufficientFunds
  return balance - amount
```

A range goes right on the parameter with `where`. Both ends are included:

```quill
fn book(guests: number where 1..500) -> text
  return "Booked for {guests} guests"
```

`book(600)` is caught before the program runs. A value worked out while it runs is checked when `book` is called.

A broken contract stops the program and says which value broke it, and whose mistake it was:

```
Problem on line 2 of bank.quill:

      require amount > 0 USD
      ^^^^^^^^^^^^^^^^^^^^^^
withdraw requires amount > 0 USD, but amount is -5 USD.
The call on line 9 gave withdraw a value it doesn't accept. Check the value before calling withdraw.
Quill found this by trying that call before running the program.
```

A call whose values are all written in the code, like `withdraw(100 USD, -5 USD)`, is tried before the program runs, so `quill check` finds the mistake. A name counts too, when its value is written in the code and never changes. Any other call is tested while the program runs. Proving a contract for every possible value comes later.

### Dates and times

```quill
show = time "2026-12-05 20:00" in "Asia/Dubai"
reminder = show - 2 hours

say "Doors open {show.weekday} at {show.hour}:00."
say "Remind guests at {reminder}."
say "That show is {days between today and show.date} days away."
say show in "Europe/London"
```

A time is one moment, shown in a time zone, so the same show is 16:00 in London. `today + 3 days`, `1 month` after 31 January (28 February), and a date read from JSON or a database all work the way a calendar does.

### Permissions

A program can only reach the network, files or settings it has been granted.

```quill
permit read "config"
permit env "STRIPE_KEY"

rates = read_file("config/rates.txt")
  on FileMissing -> "USD 1"
```

Anything else is refused with a clear error, before the program runs when the path is written in the call. A file you bring in can't give itself permits, so a compromised dependency can't quietly read your secrets or send your data somewhere.

### Executable documentation

Examples in doc comments are real tests, so documentation can't drift out of date.

```quill
--- Adds 5% VAT to a price.
--- example: with_vat(100 USD) == 105 USD
fn with_vat(price: USD) -> USD
  return price * 1.05
```

### A small web API

```quill
bring web
bring db
permit read "data"
permit write "data"

type Booking
  venue: text
  guests: number where 1..500

made = change("data/shop.db", "create table if not exists bookings (id integer primary key, venue text, guests integer)")
  on DatabaseFailed -> say "The database can't be opened."

route GET "/bookings/{id}"
  rows = query("data/shop.db", "select venue, guests from bookings where id = :id", record id = id) as list of Booking
    on DatabaseFailed -> respond 503, "The database is busy. Try again."
    on Invalid -> respond 500, "A saved booking doesn't fit Booking."
  when
    count of rows == 0 -> respond 404, "Booking not found"
    else -> respond 200, rows at 1

route POST "/bookings"
  booking = request.body as Booking
    on Invalid -> respond 400, "That isn't a booking."
  added = change("data/shop.db", "insert into bookings (venue, guests) values (:venue, :guests)", booking)
    on DatabaseFailed -> respond 503, "The database is busy. Try again."
  respond 201, booking
```

The bookings live in a SQLite file next to the program (or in PostgreSQL when you pass a `postgres://` URL instead). Values reach the SQL only through `:venue`-style names, never pasted into it, and every row read back is checked against `Booking`. The book's chapter [Putting It Online](https://ngwangshalom.github.io/Quill/online.html) takes a service like this to a hosting service, your own server, or Docker.

## Errors that teach

```
Problem on line 4 of shop.quill:

    total = price + "5"
                    ^^^
You're adding money in USD (price) and Text ("5").
Add or subtract two amounts in the same currency, like 100 USD + 50 USD.
```

And when you want to see how Quill understood your code:

```
$ quill explain shop.quill:4

Line 4:  total = price + "5"

  total         a new value (can't change)
  =             store the value on the right in total
  price + "5"   a calculation, a value
  price         money in USD, created on line 2

You're adding money in USD (price) and Text ("5").
Add or subtract two amounts in the same currency, like 100 USD + 50 USD.

Quill stopped here before running anything.
```

## The `quill` tool

| Command | What it does |
|---|---|
| `quill run file.quill` | Run a program |
| `quill check file.quill` | Find errors without running anything |
| `quill format file.quill` | Tidy the layout: spaces, blank lines and indentation |
| `quill format folder` | Tidy every Quill file in a folder and its subfolders |
| `quill lsp` | Underline those errors in an editor, tidy a file there, and say what a name is |
| `quill test` | Run project test files and count executed checks and doc examples |
| `quill test file.quill` | Run one file and count its executed checks and doc examples |
| `quill test folder` | Run the test files in one folder and its subfolders |
| `quill explain file.quill:LINE` | Show how the compiler read a line |
| `quill new NAME [TEMPLATE]` | Start a new project from a template |
| `quill update` | Choose a version of Quill to install (also `quill upgrade`) |

## Language specification

[docs/spec.md](docs/spec.md) defines exactly what Quill programs mean today: values and their kinds, exact numbers, operators, statements, `when`, tests and errors. This README shows the full design, including features that are still planned.

## How it works

Quill is implemented in **Rust**, which gives it a single-binary install, a fast virtual machine, memory safety, and a WebAssembly build for an in-browser playground.

```
source (.quill) → lexer → parser → checker → bytecode compiler → virtual machine
```

The checker is where Quill earns its keep: type mismatches, unhandled cases, missing values, undeclared failures and broken contracts are caught before anything runs.

## What Quill is not

Quill is for backend engineering, financial software, automation, reliable business applications, and AI and machine learning. That includes asking a model and training one. Operating systems, device drivers, and 3D games stay with Rust and C++.

## Roadmap

**Foundation**
- [x] [Language specification](docs/spec.md) (v0.1 draft)
- [x] Lexer and parser
- [x] `say`, values, `var` / `set`, expressions
- [x] `when` with conditions, and `when` that gives a value
- [x] Loops (`for i in 1..3`, and `for hobby in hobbies`)
- [x] Asking for data (`sum fee of roster`, `sum of prices`, `average of prices`, `get fee of roster`, `get place of desk.bookings`, `count of roster`, `average fee of roster`, `roster sorted by fee`, `prices sorted`, `prices where it > 100`)
- [x] Lists and records
- [x] Text tools (`trim`, `uppercase`, `length of`, `contains`, `starts with`, `replace`, `split ... by`, `join ... with`)
- [x] Chance tools (`random 1..100`, `pick from`, `hash`, `seed`)
- [x] Functions (`fn double(n: number) -> number`, `return`, and calls)

**Safety**
- [x] Type checker with friendly errors, in color in a terminal
- [x] `maybe`, `found`, `missing`, and exhaustive `when`
- [x] `fails`, `fail`, `on` and `try`
- [x] `quill explain`
- [x] `quill format`

**Running**
- [x] Bytecode compiler and virtual machine
- [x] `check` tests, for values and for failures, and executable doc examples
- [x] Exact `Decimal` numbers
- [x] Money (`100 USD + 50 USD`; mixed currencies are a mistake; `round half up` to match JavaScript)
- [x] Ranges on parameters (`guests: number where 1..500`)
- [x] Whole numbers (`guests: whole number where 1..500`)
- [x] Types with rules on their fields (`type Booking`, `guests: number where 1..500`)
- [x] Choices (`type Status is one of pending, paid, refunded`), with a `when` that must handle every choice
- [x] Lists that grow (`add item to orders`, `morning + evening`)
- [x] `require` / `ensure` contracts (while running, and before running for calls made of written values)

**Ecosystem**
- [x] Permissions (`permit`), files, and settings
- [x] `web` module: HTTP server and routing (`bring web`, `route`, `respond`, `allow origin`)
- [x] Services split into folders, with routes in brought files
- [x] `db` module: SQLite, built in (`bring db`, `query`, `change`)
- [x] `db` module: PostgreSQL (same `query` / `change`, URL target + `permit net`)
- [x] Passwords (`bring passwords`, `hash_password`, `check_password`)
- [x] Sessions (`bring sessions`, `issue_token`, `bearer of request`)
- [x] Dates and times with time zones built in (`today`, `now in "Asia/Dubai"`, `+ 3 days`, `days between`)
- [x] `math` module: square roots and angles (`sqrt`, `sin`, `cos`, `atan2`, `radians`)
- [x] AI module: type-checked model calls (`ask ... as Review`), Claude and OpenAI-compatible
- [x] A guide to putting a service online (hosting services, your own server, Docker)
- [x] Syntax highlighting for VS Code and Cursor ([editors/vscode](editors/vscode))
- [x] Browser playground ([playground](https://ngwangshalom.github.io/Quill/play/)): run a program in the page, share a link, and stop a loop that doesn't end
- [ ] Package manager

**Later**
- [ ] Safe concurrency
- [ ] Static verification of contracts, for every value

## Contributing

Quill is built in the open, and contributions of every size are welcome: code, documentation, examples, bug reports, and especially opinions on the language design while it's still flexible.

1. Read [CONTRIBUTING.md](CONTRIBUTING.md)
2. Look for issues labeled [`good first issue`](../../labels/good%20first%20issue)
3. Ask a question or share an idea in an [issue](../../issues)

Please follow our [Code of Conduct](CODE_OF_CONDUCT.md) in all project spaces.

## License

Quill is licensed under the [Apache License 2.0](LICENSE).
