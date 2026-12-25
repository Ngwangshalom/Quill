mod editor;
mod lsp;
mod templates;
mod update;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use quill::diagnostic::{closest_match, Diagnostic};
use quill::explain;
use quill::lexer;

const USAGE: &str = "\
Quill: write what you mean.

Usage:
  quill run FILE.quill         Run a program
  quill FILE.quill             Same thing: a file on its own runs
  quill check FILE.quill       Find problems without running anything
  quill format FILE.quill      Tidy the layout: spaces, blank lines and indentation
  quill format FOLDER          Tidy every Quill file in that folder
  quill lsp                    Report those problems to an editor, and help it with names and layout
  quill test                   Run every check and doc example in this folder
  quill test FILE.quill        Run one file and report its checks
  quill test FOLDER            Run every check and doc example in that folder
  quill explain FILE.quill:N   Show how Quill read line N
  quill new NAME               Start a project in a folder NAME; a menu asks which kind
  quill new NAME TEMPLATE      Start one from that template, with no menu
  quill tokens FILE.quill      Show how Quill reads a file, token by token
  quill update                 Choose a version of Quill to install (also: upgrade)
  quill update VERSION         Install that version, or latest
  quill help                   Show this message
  quill version                Show which version of Quill this is

A program is one statement per line:

  price = 12.50                  a value that can't change
  var total = price * 3          a value that can change
  set total = total + 1          change it
  add \"Amina\" to names           put an item at the end of a var list
  say \"Total: {total}\"           show a value; {} puts a value inside text
  check total == 38.50           a test; quill test runs these
  check pay(0) fails Declined    a test that a call fails with that name
  --- example: price > 10        a doc example, also run by quill test
  -- a comment

Numbers are exact decimals, so 0.1 + 0.2 is 0.3. Calculate with + - * / %,
compare with == != < <= > >=, and combine conditions with and, or, not.

when runs the first case whose condition is true:

  when
    total > 100 -> say \"Free delivery\"
    else -> say \"Delivery: 5\"

when can also give a value. The last case is else, so there is always one:

  delivery = when
    total > 100 -> 0
    else -> 5

A block is indented by exactly 2 spaces. A tab is a mistake.

for repeats the lines under it for each number from the first through the last,
or once for each item in a list:

  for i in 1..3
    say i

  hobbies = list \"coding\", \"reading\"
  for hobby in hobbies
    say hobby

A name created under for, like seats = table * 4, is created again on every pass.

get and sum ask a record, or a list of records, for data. for stays when each record
needs its own step. A missing amount is left out:

  sisters = record name = \"Nchang Sisters\", fee = 80000 USD
  brass = record name = \"Bamenda Brass\", fee = 150000 USD
  roster = list sisters, brass
  say sum fee of roster
  say get fee of roster

A plain list of numbers or money needs no field:

  say sum of list 2, 3, 5
  say average of list 2, 3, 5
  say list 3, 5, 2 sorted
  say list 3, 5, 2 where it > 2

where keeps the records that match. Inside it, a field is read by its name:

  say get name of roster where fee > 100000 USD
  say sum fee of roster where paid == false

count of says how many, average gives the typical amount, and sorted by puts
the records in order. sorted by highest fee puts the highest first. by gives
one row for each group, with its total or count:

  say count of roster where paid == false
  for row in sum fee of roster by city
    say \"{row.city}: {row.fee}\"
  when first of roster where name == \"Amina\"
    found act -> say act.fee
    missing -> say \"no act called Amina\"
  say average fee of roster
  say get name of roster sorted by highest fee

Text tools tidy, measure, and look inside text:

  say trim name
  say uppercase name
  say length of name
  say email contains \"@\"
  say code starts with \"INV\"
  say replace \"-\" with \" \" in code
  parts = split line by \",\"
  say join parts with \", \"

Chance tools draw a number, pick an item, or fingerprint text. seed makes
the draws the same every run, so checks can use them:

  seed 1
  ticket = random 1..1000
  winner = pick from names
  code = hash secret

get place of desk.bookings reads a field of a list on a record.
get gpa of school.acceptances reads a field of a nested record.
Name the record before the dot: first = desk.bookings at 1, then first.place.
get bookings with acts in desk is the longer form.

A record keeps named fields together. A dot reads one field, and with makes a
copy with some fields changed:

  address = record
    city = \"Anytown\"
  say address.city
  moved = address with city = \"Springfield\"

bring uses the functions and types written in another file, next to this one:

  bring billing                   -- billing.quill
  bring \"shared/money.quill\"     -- a file in another folder

permit says what a program may touch outside itself. Anything else is refused:

  permit read \"config\"
  permit env \"STRIPE_KEY\"
  rates = read_file(\"config/rates.txt\")
    on FileMissing -> \"none\"

bring web turns a program into a web service. quill run serves its routes on
PORT (8080 unless set). Many requests are answered at once: eight workers for each
core, from 32 to 256, or QUILL_WORKERS=400 for more. When every worker is busy and
the line is full, a request gets 503 at once. A route that works for more than 30
seconds is stopped (QUILL_ROUTE_SECONDS=120 allows longer; waiting for a model,
a service or the database doesn't count). Ctrl+C finishes the requests it has
before it stops. allow origin lets a
site call every route. request.headers holds each header as a field (Authorization
is request.headers.authorization); respond may send headers too:

  bring web
  allow origin \"https://kopsala.app\"
  route GET \"/hello/{name}\"
    respond 200, \"Hello, {name}!\", list \"X-Token: secret\"

bring ai asks a model. The key you permit chooses Claude or an OpenAI-compatible
service, and as checks the answer against a type:

  bring ai
  permit net \"api.anthropic.com\"
  permit env \"ANTHROPIC_API_KEY\"
  review = ask \"Rate this review from 1 to 5: {text}\" as Review
    on ModelFailed -> say \"no answer\"
    on Invalid -> say \"an answer outside Review's rules\"

bring http talks to web services. The host needs a permit:

  bring http
  permit net \"api.example.com\"
  answer = fetch(\"https://api.example.com/rates\")
    on NetworkDown -> say \"offline\"
  say answer.status

bring db keeps data in a SQLite file, or in PostgreSQL when the first argument is a
postgres:// URL. :name in the SQL is filled from a record, and as checks the rows
against a type:

  bring db
  permit read \"data\"
  permit write \"data\"
  added = change(\"data/shop.db\", \"insert into bookings (venue) values (:venue)\", hall)
    on DatabaseFailed -> 0
  rows = query(\"data/shop.db\", \"select venue from bookings\") as list of Booking
    on DatabaseFailed -> say \"the database is busy\"
    on Invalid -> say \"a row that isn't a Booking\"
  -- PostgreSQL: permit net for the host; permit env when the URL comes from env

as reads JSON text as a kind, and json writes a value as JSON:

  booking = body as Booking
    on Invalid -> say \"That isn't a booking.\"
  say json(booking)

type names the fields every record of that kind has, with rules on them:

  type Booking
    venue: text
    guests: number where 1..500
  hall = Booking venue = \"Town Hall\", guests = 120

A choice type names every value it can be. A when on one handles every choice,
or ends with else:

  type Status is one of pending, paid, refunded
  when order.status
    pending -> say \"waiting\"
    paid, refunded -> say \"done\"

A function names a piece of work. -> names the kind it gives back, and return
gives that value back. With no ->, call the function on its own line:

  fn double(n: number) -> number
    return n * 2
  say double(21)

  fn greet(name: text)
    say \"Hello, {name}\"
  greet(\"Amina\")

Money names its currency. 100 USD + 50 USD is 150 USD. 100 USD + 20 EUR
is a mistake. Money never loses a cent:

  say split 100 USD into 3              -- 33.34 USD, 33.33 USD, 33.33 USD
  say round 10.125 USD to cents         -- 10.12 USD, half to even
  say round half up 12.345 AED to cents -- 12.35 AED, like Math.round
  say 20% of 500 USD                    -- 100 USD
  say convert 100 USD to EUR at 0.92    -- 92 EUR, at the rate you write

bring passwords keeps passwords safe. Store hash_password(password), never the
password, and check a sign-in with check_password(password, stored):

  bring passwords
  stored = hash_password(\"correct horse\")
  say check_password(\"correct horse\", stored)   -- true

bring sessions keeps someone signed in. issue_token() makes a token to send
once; store hash token. bearer of request is the Bearer token, or missing:

  bring sessions
  token = issue_token()
  -- inside a route:
  when bearer of request
    found key -> say key
    missing -> respond 401, \"Send Authorization: Bearer …\"

bring math adds sqrt, sin, cos, tan, asin, acos, atan2 and radians:

  bring math
  say sqrt(3 * 3 + 4 * 4)               -- 5
  say sin(radians(30))                  -- 0.5

today and now are the date and time now, in UTC or in a zone you name. A
duration moves them, and between counts the days or hours from one to another:

  say now in \"Asia/Dubai\"
  show = time \"2026-12-05 20:00\" in \"Asia/Dubai\"
  say show - 2 hours                    -- 2026-12-05 18:00 Asia/Dubai
  say days between today and show.date
  say show.weekday                      -- Saturday

maybe means the answer might be missing:

  fn find_price(name: text) -> maybe number
    when
      name == \"bread\" -> return found 2.50
      else -> return missing

A function can fail, and the caller has to handle it:

  fn charge(amount: USD) -> text
    fails Declined
    when
      amount <= 0 USD -> fail Declined
      else -> return \"paid\"
  var receipt = charge(250 USD)
    on Declined -> say \"Card declined\"

A failure can carry a reason, and on can name it. Quill's own failures, like
Invalid and DatabaseFailed, say why too:

  fail Declined \"the card has expired\"
  receipt = charge(0 USD)
    on Declined why -> say \"Card declined: {why}\"

A statement after on, like say, runs and then stops the program. A value takes
the place of the call's answer, and the program carries on:

  receipt = charge(0 USD)
    on Declined -> \"declined\"

require says what has to be true when a function is called. ensure says what
is true when it gives back, and result is the value it gives back. When one
is false, the program stops and says which values broke it. quill check finds
it first when the call's values are written in the code:

  fn withdraw(balance: USD, amount: USD) -> USD
    require amount > 0 USD
    ensure result >= 0 USD
    return balance - amount

where gives a parameter its range, including both ends:

  fn book(guests: number where 1..500) -> text

whole number takes 120 but not 120.5, and it can have a range too:

  fn rows(guests: whole number where 1..500) -> whole number
    return round up guests / 8

A quote inside text needs no backslash when the text uses three quotes:

  \"\"\"She said \"hi\".\"\"\"

quill new starts a project from a template. Each one runs and passes its tests
straight away, with a README.md and QUILL.md, a short tour of the language:

  For everything
    app          a whole app: backend, AI, money, data, and tests
  For learning
    learn        exercises with checks that fail until you fix them
    starter      one file: values, when, for, a function, a test
  For backend work
    backend      an API for web, desktop, and mobile apps
    integration  call another service and read its JSON safely
    webhook      receive payment notices and check every field
  For AI
    ai           ask a model and check its answer against a type
    ai-backend   a service route that asks a model
  For business and finance
    finance      invoices with exact money, VAT, and contracts
    banking      accounts that can never go below zero
  For automation and general programs
    automation   read a file, count and sort, save a report
    library      reusable functions with tests, used with bring

Quill checks for a new version at most once a day and tells you when one is
out. It never updates by itself. Set QUILL_NO_UPDATE_CHECK=1 to turn this off.

The first time Quill runs, it quietly adds Quill's own colors and the feather
icon for .quill files to Cursor and VS Code, and underlines mistakes as you type.
Those editors also tidy a .quill file when you save it, like quill format,
and show what a name is when you point at it.
The feather is pale on a dark editor and deep blue on a light one.
Reload the editor window to see them, and again after an update.
Set QUILL_NO_EDITOR_SETUP=1 to leave your editor alone.

The playground runs a program in the browser, at
https://ngwangshalom.github.io/Quill/play/
It stops a run after 2,000,000 steps or 64 KB of output, so a loop that never
ends can't freeze the page. Files, the network, a database, and web routes
need quill on your computer.

Examples:
  quill new shop starter
  quill run shop/hello.quill
  quill explain shop/hello.quill:1
  quill test shop
  quill new orders backend
";

const COMMANDS: [&str; 12] = [
    "run", "check", "format", "lsp", "tokens", "test", "explain", "new", "update", "upgrade",
    "help", "version",
];

/// Quill follows a program down as deep as it is nested, and the first thread's stack
/// is only 1 MB on Windows. The parser's limits fit in this one with a lot to spare.
const STACK: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    match std::thread::Builder::new().stack_size(STACK).spawn(start) {
        Ok(quill) => quill.join().unwrap_or(ExitCode::FAILURE),
        Err(_) => start(),
    }
}

fn start() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match args.as_slice() {
        [update::CHECK_COMMAND] => return update::background_check(),
        ["lsp"] => return lsp::serve(),
        ["update" | "upgrade"] => {
            let code = update::update(None);
            editor::install();
            return code;
        }
        ["update" | "upgrade", version] => {
            let code = update::update(Some(version));
            editor::install();
            return code;
        }
        _ => {}
    }
    let code = command(&args);
    editor::install();
    update::notice();
    code
}

fn command(args: &[&str]) -> ExitCode {
    match args {
        [] => {
            eprint!("{USAGE}");
            ExitCode::FAILURE
        }
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["version" | "--version" | "-V"] => {
            println!("quill {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        // A lone argument that looks like a file is run, so `quill hello.quill` works.
        [path] if path.contains(['.', '/', '\\']) => run(path),
        ["run", path] => run(path),
        ["check", path] => check(path),
        ["format", path] => format_files(path),
        ["tokens", path] => tokens(path),
        ["test"] => test(None),
        ["test", path] => test(Some(path)),
        ["explain", target] => explain_file(target),
        ["new", name] => new_project(name, None),
        ["new", name, template] => new_project(name, Some(template)),
        ["test", ..] => {
            fail(
                "quill test accepts at most one file.\n\
                 Run it without a file to test the project folder."
                    .to_string(),
                Some("quill test".to_string()),
            );
            ExitCode::FAILURE
        }
        ["format"] => {
            fail(
                "quill format needs a file, or a folder for every Quill file in it.\n\
                 A dot is the folder you are in."
                    .to_string(),
                Some("quill format .".to_string()),
            );
            ExitCode::FAILURE
        }
        // The name other languages' tools have for it.
        ["fmt", rest @ ..] => {
            let target = rest.first().unwrap_or(&".");
            fail(
                "Quill's command for a tidy layout is a whole word: format.".to_string(),
                Some(format!("quill format {target}")),
            );
            ExitCode::FAILURE
        }
        ["explain"] => {
            fail(
                "quill explain needs a file and a line number, written as file.quill:LINE."
                    .to_string(),
                Some("quill explain hello.quill:1".to_string()),
            );
            ExitCode::FAILURE
        }
        ["new"] => {
            fail(
                format!(
                    "quill new needs a name for the project, and can take a template after it.\n\
                     The templates are:\n{}",
                    templates::listing().trim_end()
                ),
                Some("quill new shop backend".to_string()),
            );
            ExitCode::FAILURE
        }
        [command @ ("run" | "check" | "tokens")] => {
            fail(
                format!("quill {command} needs a file to work on."),
                Some(format!("quill {command} hello.quill")),
            );
            ExitCode::FAILURE
        }
        [command, rest @ ..] if !COMMANDS.contains(command) => {
            let suggestion = closest_match(command, COMMANDS).map(|fixed| {
                let mut line = vec!["quill", fixed];
                line.extend_from_slice(rest);
                line.join(" ")
            });
            fail(
                format!(
                    "Quill doesn't have a command called {command}.\n\
                     Run quill help to see what it can do."
                ),
                suggestion,
            );
            ExitCode::FAILURE
        }
        [command, ..] => {
            fail(
                format!(
                    "quill {command} was given more than it needs.\n\
                     Each command works on one file at a time."
                ),
                None,
            );
            ExitCode::FAILURE
        }
    }
}

fn run(path: &str) -> ExitCode {
    let Some(source) = read(path) else {
        return ExitCode::FAILURE;
    };
    let (chunk, files) = quill::compile_file(path, &source);
    let chunk = match chunk {
        Ok(chunk) => chunk,
        Err(problems) => return finish_files(Err(problems), &files),
    };
    let mut stdout = io::stdout().lock();
    let result = quill::vm::run(&chunk, &mut stdout).map_err(|problem| vec![problem]);
    let _ = stdout.flush();
    drop(stdout);
    if result.is_err() {
        return finish_files(result, &files);
    }
    // A program with routes answers web requests once its top has run.
    if quill::web::routes(&chunk).is_empty() {
        return ExitCode::SUCCESS;
    }
    let served = quill::web::port().and_then(|port| quill::web::serve(&chunk, port, &files));
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            fail(message, None);
            ExitCode::FAILURE
        }
    }
}

fn check(path: &str) -> ExitCode {
    let Some(source) = read(path) else {
        return ExitCode::FAILURE;
    };
    let (result, files) = quill::compile_file(path, &source);
    let result = result.map(|_| ());
    if result.is_ok() {
        println!("No problems found in {path}.");
    }
    finish_files(result, &files)
}

/// Prints any problems, each with the file it is in, and turns the result into an exit code.
fn finish_files(result: Result<(), Vec<Diagnostic>>, files: &[quill::bring::File]) -> ExitCode {
    let Err(problems) = result else {
        return ExitCode::SUCCESS;
    };
    eprint!(
        "{}",
        quill::diagnostic::for_stderr(&quill::bring::render(&problems, files))
    );
    ExitCode::FAILURE
}

fn test(target: Option<&str>) -> ExitCode {
    let root = match env::current_dir() {
        Ok(root) => root,
        Err(err) => {
            fail(
                format!(
                    "Quill couldn't see the current folder: {err}.\n\
                     Run quill test from the project folder."
                ),
                None,
            );
            return ExitCode::FAILURE;
        }
    };
    let mut files = Vec::new();
    let folder = match target {
        Some(path) if Path::new(path).is_dir() => Some(PathBuf::from(path)),
        Some(path) => {
            files.push(PathBuf::from(path));
            None
        }
        None => Some(root.clone()),
    };
    if let Some(folder) = folder {
        if let Err(message) = collect_tests(&folder, &mut files) {
            fail(message, None);
            return ExitCode::FAILURE;
        }
    }
    files.sort();
    if files.is_empty() {
        println!("Quill found no checks or examples.");
        println!("A check looks like:  check greeting == \"Hello\"");
        println!("A doc example looks like:  --- example: greeting == \"Hello\"");
        return ExitCode::SUCCESS;
    }

    let mut passed = 0;
    let mut failed = 0;
    for path in &files {
        let shown = relative(path, &root);
        let Some(source) = read(path.to_str().unwrap_or(&shown)) else {
            failed += 1;
            continue;
        };
        let (compiled, brought) = quill::compile_file(&shown, &source);
        match compiled {
            Err(problems) => {
                eprintln!("{shown}");
                eprint!(
                    "{}",
                    quill::diagnostic::for_stderr(&quill::bring::render(&problems, &brought))
                );
                failed += 1;
            }
            Ok(chunk) => {
                let mut stats = quill::vm::RunStats::default();
                let mut sink = Vec::new();
                let result = quill::vm::run_with_stats(&chunk, &mut sink, &mut stats);
                let checks = stats.checks_passed;
                passed += checks;
                match result {
                    Ok(()) => {
                        let word = if checks == 1 { "check" } else { "checks" };
                        println!("{shown}: {checks} {word} passed");
                    }
                    Err(problem) => {
                        eprintln!("{shown}");
                        eprint!(
                            "{}",
                            quill::diagnostic::for_stderr(&quill::bring::render(
                                &[problem],
                                &brought
                            ))
                        );
                        failed += 1;
                    }
                }
            }
        }
    }

    println!();
    if failed == 0 {
        let word = if passed == 1 { "check" } else { "checks" };
        println!("{passed} {word} passed.");
        ExitCode::SUCCESS
    } else {
        let passed_word = if passed == 1 { "check" } else { "checks" };
        let failed_word = if failed == 1 { "file" } else { "files" };
        println!("{passed} {passed_word} passed, {failed} {failed_word} failed.");
        ExitCode::FAILURE
    }
}

fn explain_file(target: &str) -> ExitCode {
    let Some((path, line_text)) = target.rsplit_once(':') else {
        fail(
            "quill explain needs a file and a line number, written as file.quill:LINE.".to_string(),
            Some(format!("quill explain {target}:1")),
        );
        return ExitCode::FAILURE;
    };
    if path.is_empty() {
        fail(
            "quill explain needs a file before the line number.".to_string(),
            Some("quill explain hello.quill:1".to_string()),
        );
        return ExitCode::FAILURE;
    }
    let Ok(line) = line_text.parse::<usize>() else {
        fail(
            format!(
                "{line_text} isn't a line number.\n\
                 A line number is a whole number, like 1."
            ),
            Some(format!("quill explain {path}:1")),
        );
        return ExitCode::FAILURE;
    };
    if line == 0 {
        fail(
            "Line numbers start at 1.\n\
             There is no line 0."
                .to_string(),
            Some(format!("quill explain {path}:1")),
        );
        return ExitCode::FAILURE;
    }
    let Some(source) = read(path) else {
        return ExitCode::FAILURE;
    };
    let count = if source.is_empty() {
        0
    } else {
        source.lines().count()
    };
    if line > count {
        let word = if count == 1 { "line" } else { "lines" };
        fail(
            format!(
                "{path} has {count} {word}, so line {line} isn't there.\n\
                 Pick a line that exists."
            ),
            if count == 0 {
                None
            } else {
                Some(format!("quill explain {path}:1"))
            },
        );
        return ExitCode::FAILURE;
    }
    print!("{}", explain::explain_file(path, &source, line));
    ExitCode::SUCCESS
}

fn new_project(name: &str, template: Option<&str>) -> ExitCode {
    if let Some((message, suggestion)) = invalid_project_name(name) {
        fail(message, suggestion);
        return ExitCode::FAILURE;
    }
    let template = match template {
        Some(chosen) => match templates::find(chosen) {
            Some(template) => template,
            None => {
                fail(
                    format!(
                        "Quill doesn't have a template called {chosen}.\n\
                         The templates are:\n{}",
                        templates::listing().trim_end()
                    ),
                    closest_match(chosen, templates::names())
                        .map(|fixed| format!("quill new {name} {fixed}")),
                );
                return ExitCode::FAILURE;
            }
        },
        None if io::stdin().is_terminal() && io::stderr().is_terminal() => {
            match choose_template(name) {
                Some(template) => template,
                None => {
                    println!("Nothing was created.");
                    return ExitCode::SUCCESS;
                }
            }
        }
        None => templates::find(templates::DEFAULT).expect("the default template exists"),
    };
    let dir = Path::new(name);
    if dir.exists() {
        fail(
            format!(
                "{name} already exists.\n\
                 Quill won't replace it. Pick another name, or delete that folder if you mean to start over."
            ),
            None,
        );
        return ExitCode::FAILURE;
    }
    if let Err(err) = fs::create_dir(dir) {
        fail(
            format!(
                "Quill couldn't create {name}: {err}.\n\
                 Check that you're allowed to create a folder here."
            ),
            None,
        );
        return ExitCode::FAILURE;
    }
    let files = template
        .files
        .iter()
        .chain(std::iter::once(&templates::GUIDE));
    for (path, contents) in files {
        let file = dir.join(path);
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&file, contents.replace("{{name}}", name)));
        if let Err(err) = written {
            let _ = fs::remove_dir_all(dir);
            fail(
                format!(
                    "Quill created {name} but couldn't write {path}: {err}.\n\
                     Check that you're allowed to create files in that folder."
                ),
                None,
            );
            return ExitCode::FAILURE;
        }
    }
    println!("Created {name}, a {} project.", template.name);
    println!("Run it with:   quill run {name}/{}", template.run);
    println!("Test it with:  quill test {name}");
    println!(
        "Read {name}/README.md to see what's inside, and {name}/QUILL.md for a tour of Quill."
    );
    ExitCode::SUCCESS
}

/// The template menu. `None` when the person presses Esc.
fn choose_template(name: &str) -> Option<&'static templates::Template> {
    let default = templates::TEMPLATES
        .iter()
        .position(|template| template.name == templates::DEFAULT)
        .unwrap_or(0);
    let choice = dialoguer::Select::new()
        .with_prompt(format!(
            "What kind of program is {name}? (↑ ↓ to move, Enter to choose, Esc to cancel)"
        ))
        .items(
            templates::TEMPLATES
                .iter()
                .map(templates::choice_line)
                .collect::<Vec<_>>(),
        )
        .default(default)
        .interact_opt()
        .ok()??;
    templates::TEMPLATES.get(choice)
}

fn invalid_project_name(name: &str) -> Option<(String, Option<String>)> {
    if let Some(stem) = quill::quill_stem(name) {
        return Some((
            format!(
                "{name} looks like a source file, and quill new starts a project folder.\n\
                 The name is the folder, not a .quill file."
            ),
            Some(format!("quill new {stem}")),
        ));
    }
    let ok = !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if ok {
        return None;
    }
    Some((
        format!(
            "{name} isn't a project name Quill can make a folder from.\n\
             Use letters, digits, _ and -, and start with a letter."
        ),
        Some("quill new hello".to_string()),
    ))
}

/// Gives a file, or every Quill file in a folder, the standard layout.
fn format_files(target: &str) -> ExitCode {
    let folder = Path::new(target);
    let mut files = Vec::new();
    if folder.is_dir() {
        if let Err(message) = collect_files(folder, &|_| true, &mut files) {
            fail(message, None);
            return ExitCode::FAILURE;
        }
        files.sort();
        if files.is_empty() {
            println!("There are no Quill files in {target}.");
            return ExitCode::SUCCESS;
        }
    } else {
        files.push(PathBuf::from(target));
    }

    let (mut changed, mut tidy, mut failed) = (0, 0, 0);
    for path in &files {
        let shown = relative(path, Path::new("."));
        let Some(source) = read(path.to_str().unwrap_or(&shown)) else {
            failed += 1;
            continue;
        };
        match quill::layout::format(&source) {
            Ok(formatted) if formatted == source => {
                tidy += 1;
                if !folder.is_dir() {
                    println!("{shown} already has the standard layout.");
                }
            }
            Ok(formatted) => match fs::write(path, formatted) {
                Ok(()) => {
                    changed += 1;
                    println!("Formatted {shown}.");
                }
                Err(err) => {
                    failed += 1;
                    fail(
                        format!(
                            "Quill couldn't write {shown}: {err}.\n\
                             Check that you're allowed to change the file."
                        ),
                        None,
                    );
                }
            },
            Err(problem) => {
                failed += 1;
                let _ = finish(&shown, &source, Err(vec![problem]));
            }
        }
    }
    if folder.is_dir() {
        let count = |many: usize| format!("{many} {}", if many == 1 { "file" } else { "files" });
        println!();
        print!("{} formatted, {tidy} already tidy", count(changed));
        if failed > 0 {
            print!(", {failed} left alone because of a problem");
        }
        println!(".");
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Files under `dir` that contain a `check` or a `--- example:` line.
fn collect_tests(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    collect_files(dir, &file_has_tests, files)
}

/// The Quill files under `dir` that `wanted` picks. Folders starting with `.`, `target`,
/// and links are skipped.
fn collect_files(
    dir: &Path,
    wanted: &dyn Fn(&Path) -> bool,
    files: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|err| {
        format!(
            "Quill couldn't look through {}: {err}.\n\
             Check that the folder exists and that you're allowed to read it.",
            dir.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            format!(
                "Quill couldn't read an entry in {}: {err}.\n\
                 Check that you're allowed to read that folder.",
                dir.display()
            )
        })?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|err| format!("Quill couldn't tell what {} is: {err}.", path.display()))?;
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            collect_files(&path, wanted, files)?;
        } else if quill::quill_stem(&name).is_some() && wanted(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn file_has_tests(path: &Path) -> bool {
    let Ok(source) = fs::read_to_string(path) else {
        return true;
    };
    source.lines().any(is_test_line)
}

fn is_test_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed == "check" || trimmed.starts_with("check ") || trimmed.starts_with("check\t") {
        return true;
    }
    let Some(rest) = trimmed.strip_prefix("---") else {
        return false;
    };
    rest.trim_start().starts_with("example:")
}

/// Shows `path` relative to `root`, with `/` between folders on every system,
/// so `quill test` prints the same thing on Windows as on macOS and Linux.
fn relative(path: &Path, root: &Path) -> String {
    let shown = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
    if cfg!(windows) {
        shown.replace('\\', "/")
    } else {
        shown.into_owned()
    }
}

fn tokens(path: &str) -> ExitCode {
    let Some(source) = read(path) else {
        return ExitCode::FAILURE;
    };
    let result = lexer::lex(&source).map(|tokens| {
        for token in tokens {
            let position = format!("{}:{}", token.line, token.column);
            println!("{position:<8}{}", token.kind);
        }
    });
    finish(path, &source, result.map_err(|problem| vec![problem]))
}

/// Prints any problems and turns the result into an exit code.
fn finish(path: &str, source: &str, result: Result<(), Vec<Diagnostic>>) -> ExitCode {
    let Err(problems) = result else {
        return ExitCode::SUCCESS;
    };
    let mut report = String::new();
    for (i, problem) in problems.iter().enumerate() {
        if i > 0 {
            report.push('\n');
        }
        report.push_str(&problem.render(path, source));
    }
    if problems.len() > 1 {
        let _ = write!(report, "\nQuill found {} problems.\n", problems.len());
    }
    eprint!("{}", quill::diagnostic::for_stderr(&report));
    ExitCode::FAILURE
}

fn read(path: &str) -> Option<String> {
    let Some(stem) = quill::quill_stem(path) else {
        let stem = path.rsplit_once('.').map_or(path, |(stem, _)| stem);
        fail(
            format!(
                "{path} doesn't end in .quill, so it doesn't look like Quill code.\n\
                 Quill source files use the .quill extension."
            ),
            Some(format!("{stem}.quill")),
        );
        return None;
    };
    if !path.ends_with(quill::EXTENSION) {
        let colored = io::stderr().is_terminal() && env::var_os("NO_COLOR").is_none();
        eprintln!(
            "{}",
            note(
                &format!(
                    "Quill files now end in .quill. Rename {path} to {stem}.quill.\n\
                     Files ending in .ql still work in this version, but a later one will stop reading them.\n"
                ),
                colored
            )
        );
    }
    match fs::read_to_string(path) {
        Ok(source) => Some(source),
        Err(err) => {
            fail(
                format!(
                    "Quill couldn't read {path}: {err}.\n\
                     Check that the file exists and that the path is spelled correctly."
                ),
                None,
            );
            None
        }
    }
}

/// A note beside a program's own output: "Note:" in nib orange, the rest dimmed,
/// so what the program says stands out. Plain when `colored` is false.
fn note(message: &str, colored: bool) -> String {
    if !colored {
        return format!("Note: {message}");
    }
    let message = message.trim_end_matches('\n');
    // 215 is the 256-color orange closest to nib orange, #F0A35E.
    format!("\x1b[1;38;5;215mNote:\x1b[0m \x1b[2m{message}\x1b[0m\n")
}

/// Reports a problem that isn't tied to a line of code.
fn fail(message: String, suggestion: Option<String>) {
    let mut report = format!("Problem: {message}\n");
    if let Some(suggestion) = suggestion {
        report.push_str(&format!("\nDid you mean:  {suggestion}\n"));
    }
    eprint!("{}", quill::diagnostic::for_stderr(&report));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_lists_every_template_as_quill_new_names_it() {
        assert!(USAGE.contains(templates::listing().trim_end()));
    }

    /// The menu marks the chosen line with two characters, and a terminal is often
    /// 80 wide, so a longer line would wrap or be cut off.
    #[test]
    fn every_menu_line_fits_an_80_column_terminal() {
        for template in templates::TEMPLATES {
            let line = templates::choice_line(template);
            assert!(line.chars().count() + 2 <= 80, "{line}");
        }
    }

    #[test]
    fn a_note_is_plain_unless_colored() {
        assert_eq!(note("Rename it.\n", false), "Note: Rename it.\n");
        let colored = note("Rename it.\n", true);
        assert!(colored.starts_with("\x1b[1;38;5;215mNote:\x1b[0m"));
        assert!(colored.contains("\x1b[2mRename it.\x1b[0m"));
    }

    #[test]
    fn relative_paths_use_forward_slashes_everywhere() {
        let root = Path::new("project");
        let file = root.join("tests").join("programs").join("checks.quill");
        assert_eq!(relative(&file, root), "tests/programs/checks.quill");
    }
}
