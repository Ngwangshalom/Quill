//! End-to-end tests: run the real `quill` binary the way a user would.

use std::process::{Command, Output};

fn quill(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("QUILL_NO_EDITOR_SETUP", "1")
        .output()
        .expect("quill binary should start")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Exit code 1 means Quill reported a problem; 101 would mean it panicked.
fn assert_reported_problem(output: &Output) {
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(output));
}

#[test]
fn runs_hello_world() {
    let output = quill(&["run", "tests/programs/hello.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "Hello, World!\n");
}

#[test]
fn a_file_on_its_own_runs_it() {
    let output = quill(&["tests/programs/hello.quill"]);
    assert_eq!(stdout(&output), "Hello, World!\n");
}

#[test]
fn runs_values_and_escapes() {
    let output = quill(&["run", "tests/programs/values.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Hello from Quill\nHello from Quill\n0.10\nShe said \"hi\"\tand left.\n"
    );
}

#[test]
fn typo_gets_a_readme_style_error() {
    let output = quill(&["run", "tests/programs/typo.quill"]);
    assert_reported_problem(&output);
    assert_eq!(
        stdout(&output),
        "",
        "nothing should run when there are problems"
    );
    assert_eq!(
        stderr(&output),
        "Problem on line 2 of tests/programs/typo.quill:\n\
         \n    say greting\
         \n        ^^^^^^^\
         \nThere's no value called greting.\
         \nValues must be created with greting = ... before they can be used.\
         \n\
         \nDid you mean:  say greeting\n"
    );
}

#[test]
fn reports_every_problem() {
    let output = quill(&["check", "tests/programs/many_problems.quill"]);
    assert_reported_problem(&output);
    let err = stderr(&output);
    assert!(err.contains("Problem on line 1"));
    assert!(err.contains("Problem on line 3"));
    assert!(err.ends_with("Quill found 2 problems.\n"));
}

#[test]
fn lexer_errors_stop_before_running() {
    let output = quill(&["run", "tests/programs/unclosed.quill"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("never ends"));
}

#[test]
fn check_reports_success() {
    let output = quill(&["check", "tests/programs/values.quill"]);
    assert!(output.status.success());
    assert_eq!(
        stdout(&output),
        "No problems found in tests/programs/values.quill.\n"
    );
}

#[test]
fn tokens_shows_positions() {
    let output = quill(&["tokens", "tests/programs/hello.quill"]);
    assert_eq!(
        stdout(&output),
        "1:1     say\n1:5     Text \"Hello, World!\"\n1:20    Newline\n2:1     EndOfFile\n"
    );
}

#[test]
fn missing_file_is_explained() {
    let output = quill(&["run", "nowhere.quill"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("Quill couldn't read nowhere.quill"));
}

#[test]
fn wrong_extension_is_explained() {
    let output = quill(&["hello.txt"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("Did you mean:  hello.quill"));
}

#[test]
fn misspelled_command_gets_a_suggestion() {
    let output = quill(&["rnu", "hello.quill"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("Did you mean:  quill run hello.quill"));
}

#[test]
fn command_without_file_is_explained() {
    let output = quill(&["run"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("quill run needs a file"));
}

#[test]
fn help_and_version() {
    let help = stdout(&quill(&["help"]));
    assert!(help.contains("quill run FILE.quill"));
    assert!(help.contains("quill test"));
    assert!(help.contains("quill explain FILE.quill:N"));
    assert!(help.contains("quill new NAME"));
    assert!(help.contains("check total == 38.50"));
    assert!(help.contains("--- example: price > 10"));
    assert!(help.contains("var total = price * 3"));
    assert!(help.contains("say \"Total: {total}\""));
    assert!(help.contains("total > 100 -> say \"Free delivery\""));
    assert!(help.contains("quill run shop/hello.quill"));
    assert!(help.contains("https://ngwangshalom.github.io/Quill/play/"));
    assert!(help.contains("\"\"\"She said \"hi\".\"\"\""));
    assert_eq!(
        stdout(&quill(&["--version"])),
        format!("quill {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_reported_problem(&quill(&[]));
}

#[test]
fn test_runs_checks_and_examples() {
    // Run inside tests/programs, so files in the project folder don't change the count.
    let programs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs");
    let output = quill_in(&programs, &["test"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("checks.quill: 3 checks passed"));
    assert!(out.contains("receipt.quill: 3 checks passed"));
    assert!(out.contains("bring/billing.quill: 1 check passed"), "{out}");
    assert!(out.ends_with("\n7 checks passed.\n"), "{out}");
}

#[test]
fn test_runs_the_checks_in_one_folder() {
    let programs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs");
    let output = quill_in(&programs, &["test", "bring"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("bring/billing.quill: 1 check passed"), "{out}");
    assert!(!out.contains("checks.quill"), "{out}");
    assert!(out.ends_with("\n1 check passed.\n"), "{out}");
}

#[test]
fn explain_describes_a_line() {
    let output = quill(&["explain", "tests/programs/checks.quill:1"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("Line 1:  greeting = \"Hello\""));
    assert!(out.contains("a new value (can't change)"));
    assert!(out.contains("Text"));
}

#[test]
fn explain_needs_a_line() {
    let output = quill(&["explain"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("file.quill:LINE"));
    assert!(stderr(&output).contains("Did you mean:  quill explain hello.quill:1"));
}

#[test]
fn a_missing_line_is_explained() {
    let output = quill(&["explain", "tests/programs/hello.quill:9"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("isn't there"));
}

#[test]
fn new_starts_a_project_that_runs_and_tests() {
    let root = scratch("new-project");
    let output = quill_in(&root, &["new", "shop"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("Created shop, a starter project."));
    assert!(root.join("shop/README.md").exists());
    assert!(root.join("shop/QUILL.md").exists());

    let output = quill_in(&root, &["run", "shop/hello.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).starts_with("Hello, Amina!\n"));

    let output = quill_in(&root, &["test"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("shop/hello.quill: 2 checks passed"));
}

/// Every template checks, and its tests pass, the moment it is made. The learning
/// exercises are meant to fail until they are solved, so they only have to check.
#[test]
fn every_template_starts_a_project_that_checks_and_tests() {
    let root = scratch("new-templates");
    let templates = [
        "app",
        "learn",
        "starter",
        "backend",
        "integration",
        "webhook",
        "ai",
        "ai-backend",
        "finance",
        "banking",
        "automation",
        "library",
    ];
    for template in templates {
        let name = format!("p-{template}");
        let output = quill_in(&root, &["new", &name, template]);
        assert!(output.status.success(), "{template}: {}", stderr(&output));
        assert!(stdout(&output).contains(&format!("Created {name}, a {template} project.")));
        let readme = std::fs::read_to_string(root.join(&name).join("README.md")).unwrap();
        assert!(readme.starts_with(&format!("# {name}\n")), "{template}");
        assert!(!readme.contains("{{"), "{template}");

        let mut files = Vec::new();
        quill_files(&root.join(&name), &mut files);
        assert!(!files.is_empty(), "{template}");
        for file in files {
            let output = quill_in(&root, &["check", file.to_str().unwrap()]);
            assert!(
                output.status.success(),
                "{}: {}",
                file.display(),
                stderr(&output)
            );
        }

        let output = quill_in(&root, &["test", &name]);
        if template == "learn" {
            assert!(
                stderr(&output).contains("01-values.quill"),
                "{}",
                stderr(&output)
            );
        } else {
            assert!(output.status.success(), "{template}: {}", stderr(&output));
            assert!(stdout(&output).contains("passed"), "{template}");
        }
    }
}

#[test]
fn the_guide_in_every_project_runs() {
    let root = scratch("new-guide");
    assert!(quill_in(&root, &["new", "tour", "starter"])
        .status
        .success());
    let guide = std::fs::read_to_string(root.join("tour/QUILL.md")).unwrap();
    let start = guide.find("```quill\n").unwrap() + "```quill\n".len();
    let end = start + guide[start..].find("```").unwrap();
    std::fs::write(root.join("guide.quill"), &guide[start..end]).unwrap();
    let output = quill_in(&root, &["test", "guide.quill"]);
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn new_suggests_the_template_meant() {
    let root = scratch("new-typo");
    let output = quill_in(&root, &["new", "shop", "bakend"]);
    assert_reported_problem(&output);
    let err = stderr(&output);
    assert!(
        err.contains("Quill doesn't have a template called bakend."),
        "{err}"
    );
    assert!(
        err.contains("Did you mean:  quill new shop backend"),
        "{err}"
    );
    assert!(!root.join("shop").exists());
}

fn quill_files(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            quill_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "quill") {
            files.push(path);
        }
    }
}

#[test]
fn new_wont_replace_a_folder() {
    let root = scratch("new-exists");
    assert!(quill_in(&root, &["new", "shop"]).status.success());
    let output = quill_in(&root, &["new", "shop"]);
    assert_reported_problem(&output);
    assert!(stderr(&output).contains("already exists"));
}

#[test]
fn a_failed_check_fails_the_test_run() {
    let root = scratch("failed-check");
    let file = root.join("shop.quill");
    std::fs::write(&file, "greeting = \"Hello\"\ncheck greeting == \"Hi\"\n").unwrap();
    let output = quill_in(&root, &["test"]);
    assert_reported_problem(&output);
    let err = stderr(&output);
    assert!(err.contains("This check failed"));
    assert!(err.contains("\"Hello\""));
    assert!(err.contains("\"Hi\""));
    assert!(stdout(&output).contains("0 checks passed, 1 file failed."));
}

#[test]
fn runs_arithmetic_text_values_var_set_and_when() {
    let output = quill(&["run", "tests/programs/receipt.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Items: 3 x 12.50\nTotal: 37.80\nVisits: 1\nDelivery: 5\n"
    );
}

#[test]
fn adding_text_to_a_number_matches_the_readme() {
    let output = quill(&["run", "tests/programs/kind_mistake.quill"]);
    assert_reported_problem(&output);
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "Problem on line 2 of tests/programs/kind_mistake.quill:\n\
         \n    total = price + \"5\"\
         \n                    ^^^\
         \nYou're adding Number (price) to Text (\"5\").\
         \nQuill won't guess which one you meant.\
         \n\
         \nDid you mean:  total = price + 5\n"
    );
}

#[test]
fn set_needs_var() {
    let output = quill(&["check", "tests/programs/not_var.quill"]);
    assert_reported_problem(&output);
    let err = stderr(&output);
    assert!(err.contains("name can't change, because it isn't marked var."));
    assert!(err.contains("    var name = \"Amina\""));
}

#[test]
fn dividing_by_zero_stops_the_program_with_an_explanation() {
    let output = quill(&["run", "tests/programs/divide_by_zero.quill"]);
    assert_reported_problem(&output);
    assert_eq!(stdout(&output), "Before\n");
    let err = stderr(&output);
    assert!(err.contains("Problem on line 3"));
    assert!(err.contains("This divides by zero, which has no answer."));
}

#[test]
fn update_explains_how_to_update_a_copy_built_from_source() {
    let output = quill(&["update"]);
    assert_reported_problem(&output);
    let err = stderr(&output);
    assert!(err.contains("built from source with cargo, so quill update can't replace it"));
    assert!(err.contains("cargo install --path . --force"));
}

#[test]
fn upgrade_is_another_name_for_update() {
    for args in [
        &["upgrade"][..],
        &["upgrade", "latest"],
        &["update", "0.2.0"],
    ] {
        let output = quill(args);
        assert_reported_problem(&output);
        assert!(stderr(&output).contains("quill update can't replace it"));
    }
}

#[test]
fn update_is_suggested_for_a_typo() {
    let output = quill(&["upate"]);
    assert!(stderr(&output).contains("Did you mean:  quill update"));
}

fn quill_in(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(args)
        .current_dir(dir)
        .env("QUILL_NO_EDITOR_SETUP", "1")
        .output()
        .expect("quill binary should start")
}

fn scratch(name: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn targeted_tests_count_executed_assertions() {
    let dir = scratch("executed-checks");
    std::fs::write(dir.join("selected.quill"), "fn verify()\n  check 1 == 1\nverify()\nfor i in 1..3\n  check i > 0\nwhen\n  false -> check 1 == 2\n  else -> say \"ok\"\n--- example: 2 == 2\n").unwrap();
    std::fs::write(dir.join("other.quill"), "check 1 == 2\n").unwrap();
    let output = quill_in(&dir, &["test", "selected.quill"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "selected.quill: 5 checks passed\n\n5 checks passed.\n"
    );
    let output = quill_in(&dir, &["test"]);
    assert_reported_problem(&output);
    assert!(stdout(&output).contains("5 checks passed, 1 file failed."));
}

#[test]
fn targeted_tests_keep_passes_before_failure() {
    let dir = scratch("partial-checks");
    std::fs::write(
        dir.join("case.quill"),
        "check 1 == 1\ncheck 1 == 2\ncheck 2 == 2\n",
    )
    .unwrap();
    let output = quill_in(&dir, &["test", "case.quill"]);
    assert_reported_problem(&output);
    assert!(stdout(&output).contains("1 check passed, 1 file failed."));
}

#[test]
fn targeted_tests_validate_files_and_accept_zero_checks() {
    let dir = scratch("test-paths");
    std::fs::write(dir.join("empty.quill"), "say \"hello\"\n").unwrap();
    let output = quill_in(&dir, &["test", "empty.quill"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("0 checks passed."));
    for args in [
        &["test", "missing.quill"][..],
        &["test", "empty.txt"],
        &["test", "a.quill", "b.quill"],
    ] {
        assert_reported_problem(&quill_in(&dir, args));
    }
}

#[test]
fn remainder_overflow_reports_a_problem_without_panicking() {
    let dir = scratch("remainder-overflow");
    std::fs::write(
        dir.join("case.quill"),
        "var n = -170141183460469231731687303715884105727 - 1\nsay n % -1\n",
    )
    .unwrap();
    let output = quill_in(&dir, &["run", "case.quill"]);
    assert_reported_problem(&output);
    assert!(!stderr(&output).contains("panicked"));
}

#[test]
fn bring_uses_the_functions_and_types_of_other_files() {
    let output = quill(&["run", "tests/programs/bring/app.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "Amina pays 100 USD\n");
}

#[test]
fn a_missing_brought_file_suggests_the_closest_one() {
    let output = quill(&["run", "tests/programs/bring/typo.quill"]);
    assert_reported_problem(&output);
    let text = stderr(&output);
    assert!(text.contains("there's no file biling.quill"), "{text}");
    assert!(text.contains("Did you mean:  bring billing"), "{text}");
}

#[test]
fn a_problem_in_a_brought_file_shows_that_file() {
    let output = quill(&["run", "tests/programs/bring/uses_broken.quill"]);
    assert_reported_problem(&output);
    let text = stderr(&output);
    assert!(
        text.starts_with(
            "Problem on line 2 of tests/programs/bring/broken.quill:\n\n      return \"many\""
        ),
        "{text}"
    );
}

#[test]
fn files_and_settings_need_permits() {
    let output = quill(&["run", "tests/programs/files/rates.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Rates: USD 1\n\nno such file\ntrue\nnot set\n"
    );
}

#[test]
fn a_path_cannot_leave_its_permitted_folder() {
    let output = quill(&["run", "tests/programs/files/escape.quill"]);
    assert_reported_problem(&output);
    let text = stderr(&output);
    assert!(
        text.contains("read_file can't read config/../rates.quill"),
        "{text}"
    );
}

#[test]
fn try_on_its_own_line_explains_on() {
    let output = quill(&["check", "tests/programs/files/bare_try.quill"]);
    assert_reported_problem(&output);
    let text = stderr(&output);
    assert!(
        text.contains("try can't stand on a line by itself."),
        "{text}"
    );
    assert!(text.contains("on CantWrite -> fail CantWrite"), "{text}");
    assert!(
        text.contains("Did you mean:  write_file(\"out/note.txt\", text)"),
        "{text}"
    );
    assert!(!text.contains("say try"), "{text}");
}

/// Answers each request on a port of this computer with `status` and `body`, and
/// echoes the request's own body back when it has one.
fn serve(status: &'static str, body: &'static str) -> u16 {
    serve_with(status, body, true)
}

fn serve_with(status: &'static str, body: &'static str, echo: bool) -> u16 {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut sent = vec![0; length];
            let _ = reader.read_exact(&mut sent);
            let reply = if echo && length > 0 {
                String::from_utf8_lossy(&sent).into_owned()
            } else {
                body.to_string()
            };
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    port
}

fn run_program(source: &str) -> Output {
    let dir =
        std::env::temp_dir().join(format!("quill-cli-{}-{}", std::process::id(), source.len()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.quill"), source).unwrap();
    quill_in(&dir, &["run", "app.quill"])
}

#[test]
fn fetch_and_post_talk_to_a_web_service() {
    let port = serve("200 OK", r#"{"rate": 0.92}"#);
    let source = format!(
        "bring http\npermit net \"127.0.0.1\"\n\ntype Rate\n  rate: number\n\n\
         answer = fetch(\"http://127.0.0.1:{port}/rates\")\n  on NetworkDown -> say \"offline\"\n\
         say answer.status\nrate = answer.body as Rate\n  on Invalid -> Rate rate = 0\nsay rate.rate\n\
         reply = post(\"http://127.0.0.1:{port}/echo\", json(list 1, 2))\n  on NetworkDown -> say \"offline\"\n\
         say reply.body\n"
    );
    let output = run_program(&source);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "200\n0.92\n[1,2]\n");
}

#[test]
fn an_error_status_is_still_an_answer_and_no_host_is_network_down() {
    let port = serve("404 Not Found", "no such page");
    let source = format!(
        "bring http\npermit net \"127.0.0.1\"\n\
         answer = fetch(\"http://127.0.0.1:{port}/missing\")\n  on NetworkDown -> say \"offline\"\n\
         say \"{{answer.status}} {{answer.body}}\"\n\
         gone = fetch(\"http://127.0.0.1:1/\")\n  on NetworkDown -> say \"offline\"\nsay gone.status\n"
    );
    let output = run_program(&source);
    assert_eq!(
        stdout(&output),
        "404 no such page\noffline\n",
        "stderr: {}",
        stderr(&output)
    );
}

fn run_with_settings(source: &str, settings: &[(&str, String)]) -> Output {
    let dir =
        std::env::temp_dir().join(format!("quill-ai-{}-{}", std::process::id(), source.len()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.quill"), source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_quill"));
    command
        .args(["run", "app.quill"])
        .current_dir(&dir)
        .env("QUILL_NO_EDITOR_SETUP", "1")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("QUILL_AI_MODEL");
    for (name, value) in settings {
        command.env(name, value);
    }
    command.output().expect("quill binary should start")
}

const ASKING: &str = "bring ai\npermit net \"127.0.0.1\"\npermit env \"ANTHROPIC_API_KEY\"\n";

#[test]
fn ask_gives_back_the_model_text() {
    let port = serve_with(
        "200 OK",
        r#"{"type":"message","stop_reason":"end_turn","content":[{"type":"text","text":"A short summary."}]}"#,
        false,
    );
    let source = format!(
        "{ASKING}summary = ask \"Summarize this.\"\n  on ModelFailed -> \"none\"\nsay summary\n"
    );
    let output = run_with_settings(
        &source,
        &[
            ("ANTHROPIC_API_KEY", "test".to_string()),
            ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}")),
        ],
    );
    assert_eq!(
        stdout(&output),
        "A short summary.\n",
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn ask_as_a_type_checks_the_answer() {
    let good = serve_with(
        "200 OK",
        r#"{"type":"message","stop_reason":"end_turn","content":[{"type":"text","text":"{\"stars\": 4, \"note\": null}"}]}"#,
        false,
    );
    let broken = serve_with(
        "200 OK",
        r#"{"type":"message","stop_reason":"end_turn","content":[{"type":"text","text":"{\"stars\": 9, \"note\": null}"}]}"#,
        false,
    );
    let source = format!(
        "{ASKING}type Review\n  stars: number where 1..5\n  note: maybe text\n\
         review = ask \"Rate it.\" as Review\n  on ModelFailed -> Review stars = 1, note = missing\n  on Invalid -> Review stars = 3, note = missing\n\
         say review.stars\n"
    );
    for (port, wanted) in [(good, "4\n"), (broken, "3\n")] {
        let output = run_with_settings(
            &source,
            &[
                ("ANTHROPIC_API_KEY", "test".to_string()),
                ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}")),
            ],
        );
        assert_eq!(stdout(&output), wanted, "stderr: {}", stderr(&output));
    }
}

#[test]
fn a_refusal_or_an_error_is_model_failed_and_a_missing_key_stops() {
    let refused = serve_with(
        "200 OK",
        r#"{"type":"message","stop_reason":"refusal","content":[]}"#,
        false,
    );
    let overloaded = serve_with(
        "529 Overloaded",
        r#"{"type":"error","error":{"type":"overloaded_error","message":"busy"}}"#,
        false,
    );
    let source =
        format!("{ASKING}answer = ask \"Hello\"\n  on ModelFailed -> \"no answer\"\nsay answer\n");
    for port in [refused, overloaded] {
        let output = run_with_settings(
            &source,
            &[
                ("ANTHROPIC_API_KEY", "test".to_string()),
                ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}")),
            ],
        );
        assert_eq!(
            stdout(&output),
            "no answer\n",
            "stderr: {}",
            stderr(&output)
        );
    }
    let output = run_with_settings(&source, &[]);
    assert_reported_problem(&output);
    assert!(
        stderr(&output).contains("ask needs the setting ANTHROPIC_API_KEY, but it isn't set."),
        "{}",
        stderr(&output)
    );
}

#[test]
fn ask_works_with_an_openai_compatible_service() {
    let port = serve_with(
        "200 OK",
        r#"{"choices":[{"message":{"role":"assistant","content":"Hello from the service.","refusal":null}}]}"#,
        false,
    );
    let source = "bring ai\npermit net \"127.0.0.1\"\npermit env \"OPENAI_API_KEY\"\n\
                  answer = ask \"Hello\"\n  on ModelFailed -> \"none\"\nsay answer\n";
    let output = run_with_settings(
        source,
        &[
            ("OPENAI_API_KEY", "test".to_string()),
            ("OPENAI_BASE_URL", format!("http://127.0.0.1:{port}/v1")),
            ("QUILL_AI_MODEL", "local-model".to_string()),
        ],
    );
    assert_eq!(
        stdout(&output),
        "Hello from the service.\n",
        "stderr: {}",
        stderr(&output)
    );
}

fn http_exchange(port: u16, request: &str) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    // Long enough for a busy computer. The read ends as soon as the server closes.
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(20)));
    let _ = write!(stream, "{request}");
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    reply
}

/// The first line `server` prints that starts with `start`, waiting for it to appear.
/// The error is everything it printed instead.
fn wait_for_line(server: &mut std::process::Child, start: &str) -> Result<String, String> {
    use std::io::BufRead;
    let stdout = server.stdout.take().unwrap();
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut printed = String::new();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match lines.recv_timeout(left) {
            Ok(line) if line.starts_with(start) => return Ok(line),
            Ok(line) => printed.push_str(&format!("{line}\n")),
            Err(_) => return Err(printed),
        }
    }
}

fn with_web_server(source: &str, run: impl FnOnce(u16, &mut std::process::Child)) {
    with_web_server_env(source, &[], run);
}

/// A port nothing answers on, different for each test.
///
/// It never opens a listener to find one. On a Mac, a program that another test starts
/// at that moment can inherit the listener, and then take the requests meant for the
/// server until it ends. These ports are below the ones the system hands out itself.
fn unused_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        let step = std::process::id()
            .wrapping_mul(97)
            .wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
        let port = 10_000 + (step % 20_000) as u16;
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            return port;
        }
    }
}

fn with_web_server_env(
    source: &str,
    settings: &[(&str, &str)],
    run: impl FnOnce(u16, &mut std::process::Child),
) {
    let port = unused_port();
    let dir = std::env::temp_dir().join(format!("quill-web-{}-{}", std::process::id(), port));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.quill"), source).unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["run", "app.quill"])
        .current_dir(&dir)
        .env("QUILL_NO_EDITOR_SETUP", "1")
        .env("PORT", port.to_string())
        .envs(settings.iter().copied())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = false;
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            ready = true;
            break;
        }
        if let Ok(Some(status)) = server.try_wait() {
            let mut err = String::new();
            if let Some(mut stderr) = server.stderr.take() {
                use std::io::Read;
                let _ = stderr.read_to_string(&mut err);
            }
            panic!("quill run exited early ({status}): {err}");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        ready,
        "quill run never accepted a connection on port {port}"
    );
    run(port, &mut server);
    let _ = server.kill();
    let _ = server.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_program_with_routes_serves_them() {
    with_web_server(
        "bring web\nroute GET \"/hello/{name}\"\n  respond 200, \"Hello, {name}!\"\n",
        |port, _| {
            let reply = http_exchange(
                port,
                "GET /hello/Amina HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            );
            assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
            assert!(reply.ends_with("Hello, Amina!"), "{reply}");
        },
    );
}

#[test]
fn a_route_reads_headers_and_allow_origin_adds_cors() {
    with_web_server(
        "bring web\nallow origin \"https://kopsala.app\"\n\
         route GET \"/me\"\n  respond 200, request.headers.authorization, list \"X-Token: secret\"\n",
        |port, _| {
            let reply = http_exchange(
                port,
                "GET /me HTTP/1.1\r\nHost: localhost\r\nOrigin: https://kopsala.app\r\n\
                 Authorization: Bearer abc\r\nConnection: close\r\n\r\n",
            );
            assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
            assert!(
                reply.to_ascii_lowercase().contains("access-control-allow-origin: https://kopsala.app"),
                "{reply}"
            );
            assert!(
                reply.to_ascii_lowercase().contains("x-token: secret"),
                "{reply}"
            );
            assert!(reply.ends_with("Bearer abc"), "{reply}");

            let preflight = http_exchange(
                port,
                "OPTIONS /me HTTP/1.1\r\nHost: localhost\r\nOrigin: https://kopsala.app\r\n\
                 Access-Control-Request-Method: GET\r\nConnection: close\r\n\r\n",
            );
            assert!(preflight.starts_with("HTTP/1.1 204"), "{preflight}");
            assert!(
                preflight
                    .to_ascii_lowercase()
                    .contains("access-control-allow-origin: https://kopsala.app"),
                "{preflight}"
            );
        },
    );
}

#[test]
fn a_body_over_one_megabyte_is_refused() {
    with_web_server(
        "bring web\nroute POST \"/data\"\n  respond 200, request.body\n",
        |port, _| {
            let big = "x".repeat(1_048_577);
            let request = format!(
                "POST /data HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{big}",
                big.len()
            );
            let reply = http_exchange(port, &request);
            assert!(reply.starts_with("HTTP/1.1 413"), "{reply}");
            assert!(reply.contains("larger than 1 MB"), "{reply}");
        },
    );
}

#[test]
fn the_server_answers_two_requests_at_once() {
    use std::io::{Read, Write};
    // A service that waits 2 s before answering, so a route that fetches it holds a worker.
    let upstream_port = slow_upstream(2);
    let source = format!(
        "bring web\nbring http\npermit net \"127.0.0.1\"\n\
         route GET \"/slow\"\n  answer = fetch(\"http://127.0.0.1:{upstream_port}/wait\")\n    on NetworkDown -> respond 500, \"down\"\n  respond 200, answer.body\n\
         route GET \"/fast\"\n  respond 200, \"fast\"\n"
    );
    with_web_server(&source, |port, _| {
        let slow = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
            let _ = write!(
                stream,
                "GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            );
            let mut reply = String::new();
            let _ = stream.read_to_string(&mut reply);
            reply
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        let started = std::time::Instant::now();
        let fast = http_exchange(
            port,
            "GET /fast HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        let waited = started.elapsed();
        let slow_reply = slow.join().unwrap();
        assert!(fast.ends_with("fast"), "{fast}");
        assert!(slow_reply.ends_with("slow"), "{slow_reply}");
        assert!(
            waited < std::time::Duration::from_millis(500),
            "fast waited {waited:?}, so requests were not answered at once"
        );
    });
}

/// A service that waits `seconds` before answering each request, one at a time.
fn slow_upstream(seconds: u64) -> u16 {
    use std::io::{BufRead, BufReader, Write};
    let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = upstream.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in upstream.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nslow"
            );
        }
    });
    port
}

/// Sends a request on its own thread and gives back the reply when it comes.
fn send_later(port: u16, path: &'static str) -> std::thread::JoinHandle<String> {
    use std::io::{Read, Write};
    std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
        let _ = write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        );
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        reply
    })
}

#[test]
fn the_server_says_how_many_workers_it_started() {
    use std::io::{BufRead, BufReader};
    with_web_server_env(
        "bring web\nroute GET \"/hello\"\n  respond 200, \"hi\"\n",
        &[("QUILL_WORKERS", "7")],
        |_, server| {
            let mut first = String::new();
            let _ = BufReader::new(server.stdout.take().unwrap()).read_line(&mut first);
            assert!(first.contains(" with 7 workers. "), "{first}");
        },
    );
}

#[test]
fn quill_workers_that_isnt_a_number_stops_the_server() {
    let dir = std::env::temp_dir().join(format!("quill-workers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.quill"),
        "bring web\nroute GET \"/hello\"\n  respond 200, \"hi\"\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["run", "app.quill"])
        .current_dir(&dir)
        .env("QUILL_NO_EDITOR_SETUP", "1")
        .env("QUILL_WORKERS", "lots")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!output.status.success());
    let text = stderr(&output);
    assert!(
        text.contains("QUILL_WORKERS is \"lots\", which isn't a number of workers"),
        "{text}"
    );
    assert!(text.contains("like QUILL_WORKERS=200"), "{text}");
}

#[test]
fn a_full_server_answers_503_at_once() {
    use std::io::Read;
    let upstream = slow_upstream(2);
    let source = format!(
        "bring web\nbring http\npermit net \"127.0.0.1\"\n\
         route GET \"/slow\"\n  answer = fetch(\"http://127.0.0.1:{upstream}/wait\")\n    on NetworkDown -> respond 500, \"down\"\n  respond 200, answer.body\n\
         route GET \"/fast\"\n  respond 200, \"fast\"\n"
    );
    with_web_server_env(&source, &[("QUILL_WORKERS", "1")], |port, server| {
        // One request holds the only worker, and one waits in line.
        let held = send_later(port, "/slow");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let waiting = send_later(port, "/slow");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let started = std::time::Instant::now();
        let full = http_exchange(
            port,
            "GET /fast HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        let waited = started.elapsed();
        assert!(full.starts_with("HTTP/1.1 503"), "{full}");
        assert!(
            full.to_ascii_lowercase().contains("retry-after: 1"),
            "{full}"
        );
        assert!(full.contains("all 1 workers are answering"), "{full}");
        assert!(
            waited < std::time::Duration::from_millis(500),
            "the 503 took {waited:?}; it should not wait for a worker"
        );
        // The two that were let in are still answered.
        assert!(held.join().unwrap().ends_with("slow"));
        assert!(waiting.join().unwrap().ends_with("slow"));

        let mut stdout = server.stdout.take().unwrap();
        let _ = server.kill();
        let _ = server.wait();
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        assert!(
            text.lines().any(|line| line.starts_with("GET /fast 503 ")),
            "{text}"
        );
        assert!(text.contains("like QUILL_WORKERS=2"), "{text}");
    });
}

#[test]
fn a_route_that_works_too_long_is_stopped_and_the_server_keeps_answering() {
    use std::io::Read;
    let source = "bring web\n\
        route GET \"/forever\"\n  var total = 0\n  for i in 1..1000000000000\n    set total = total + i\n  respond 200, total\n\
        route GET \"/fast\"\n  respond 200, \"fast\"\n";
    with_web_server_env(source, &[("QUILL_ROUTE_SECONDS", "1")], |port, server| {
        let started = std::time::Instant::now();
        let stopped = send_later(port, "/forever").join().unwrap();
        let took = started.elapsed();
        assert!(stopped.starts_with("HTTP/1.1 500"), "{stopped}");
        assert!(
            took < std::time::Duration::from_secs(4),
            "the route was stopped after {took:?}, not about 1 s"
        );
        let fast = http_exchange(
            port,
            "GET /fast HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(fast.ends_with("fast"), "{fast}");

        let mut stderr_text = String::new();
        let mut stdout_text = String::new();
        let mut stdout = server.stdout.take().unwrap();
        let mut stderr = server.stderr.take().unwrap();
        let _ = server.kill();
        let _ = server.wait();
        let _ = stdout.read_to_string(&mut stdout_text);
        let _ = stderr.read_to_string(&mut stderr_text);
        let log = stdout_text + &stderr_text;
        assert!(
            log.contains("This route worked for more than 1 second and hadn't finished"),
            "{log}"
        );
        assert!(log.contains("QUILL_ROUTE_SECONDS=2"), "{log}");
    });
}

#[test]
fn waiting_for_another_service_does_not_count_against_the_route() {
    let upstream = slow_upstream(2);
    let source = format!(
        "bring web\nbring http\npermit net \"127.0.0.1\"\n\
         route GET \"/slow\"\n  answer = fetch(\"http://127.0.0.1:{upstream}/wait\")\n    on NetworkDown -> respond 500, \"down\"\n  respond 200, answer.body\n"
    );
    with_web_server_env(&source, &[("QUILL_ROUTE_SECONDS", "1")], |port, _| {
        let reply = send_later(port, "/slow").join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.ends_with("slow"), "{reply}");
    });
}

#[test]
fn quill_route_seconds_that_isnt_a_number_stops_the_server() {
    let dir = std::env::temp_dir().join(format!("quill-route-seconds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.quill"),
        "bring web\nroute GET \"/hello\"\n  respond 200, \"hi\"\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["run", "app.quill"])
        .current_dir(&dir)
        .env("QUILL_NO_EDITOR_SETUP", "1")
        .env("QUILL_ROUTE_SECONDS", "soon")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!output.status.success());
    let text = stderr(&output);
    assert!(
        text.contains("QUILL_ROUTE_SECONDS is \"soon\", which isn't a number of seconds"),
        "{text}"
    );
}

#[test]
fn a_service_stores_a_password_hash_and_checks_a_login() {
    let source = "bring web\nbring passwords\n\
        route POST \"/login\"\n  stored = hash_password(\"correct horse\")\n  when\n    check_password(request.body, stored) -> respond 200, \"welcome\"\n    else -> respond 401, \"wrong password\"\n";
    with_web_server(source, |port, _| {
        let login = |password: &str| {
            http_exchange(
                port,
                &format!(
                    "POST /login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{password}",
                    password.len()
                ),
            )
        };
        let right = login("correct horse");
        assert!(
            right.starts_with("HTTP/1.1 200") && right.ends_with("welcome"),
            "{right}"
        );
        let wrong = login("correct-horse");
        assert!(wrong.starts_with("HTTP/1.1 401"), "{wrong}");
    });
}

#[test]
fn each_request_gets_a_log_line_without_the_query() {
    with_web_server(
        "bring web\nroute GET \"/hello\"\n  respond 200, \"hi\"\n",
        |port, server| {
            let reply = http_exchange(
                port,
                "GET /hello?token=secret HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            );
            // The server answers first and writes the log line after, so wait for the line.
            let line = wait_for_line(server, "GET /hello").unwrap_or_else(|printed| {
                panic!("no log line. The server printed: {printed}\nIt answered: {reply}")
            });
            assert!(line.starts_with("GET /hello 200 "), "{line}");
            assert!(line.ends_with("ms"), "{line}");
            assert!(!line.contains("token"), "the log has the query: {line}");
        },
    );
}

#[test]
fn a_file_ending_in_ql_still_runs_with_a_note() {
    let output = quill(&["run", "tests/programs/old/hello.ql"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "still runs\n");
    let text = stderr(&output);
    assert!(
        text.contains("Note: Quill files now end in .quill. Rename tests/programs/old/hello.ql to tests/programs/old/hello.quill."),
        "{text}"
    );
}

#[test]
fn bring_still_finds_a_file_ending_in_ql() {
    let output = quill(&["run", "tests/programs/old/shop.quill"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "5 USD\n");
}

#[test]
fn a_file_with_another_ending_is_refused() {
    let output = quill(&["run", "notes.txt"]);
    assert_reported_problem(&output);
    let text = stderr(&output);
    assert!(text.contains("notes.txt doesn't end in .quill"), "{text}");
    assert!(text.contains("Did you mean:  notes.quill"), "{text}");
}

#[test]
fn the_sample_programs_in_the_repository_still_work() {
    for path in [
        "hello.quill",
        "examples/events/main.quill",
        "examples/myapi/server.quill",
        "examples/gate/server.quill",
        "examples/draw/draw.quill",
        "examples/draw/server.quill",
        "examples/reviews/server.quill",
        "examples/school/report.quill",
        "examples/market/server.quill",
        "examples/invoices/server.quill",
    ] {
        let output = quill(&["check", path]);
        assert!(output.status.success(), "{path}: {}", stderr(&output));
    }
    let output = quill(&["test", "examples/market/pricing.quill"]);
    assert!(output.status.success(), "{}", stderr(&output));
    for path in [
        "examples/invoices/money.quill",
        "examples/invoices/demo.quill",
    ] {
        let output = quill(&["test", path]);
        assert!(output.status.success(), "{path}: {}", stderr(&output));
    }
}

const SHOP: &str = "bring db\npermit read \"data\"\npermit write \"data\"\n\n\
type Booking\n  name: text\n  fee: USD\n  paid: true/false\n\n\
fn setup()\n  fails DatabaseFailed\n  made = try change(\"data/shop.db\", \"create table if not exists bookings (id integer primary key, name text unique, fee text, paid boolean)\")\n\n\
fn unpaid() -> list of Booking\n  fails DatabaseFailed, Invalid\n  return try query(\"data/shop.db\", \"select name, fee, paid from bookings where paid = :paid order by id\", record paid = false) as list of Booking\n\n\
setup()\n  on DatabaseFailed -> say \"no database\"\n\
amina = Booking name = \"Amina\", fee = 1500.50 USD, paid = false\n\
added = change(\"data/shop.db\", \"insert into bookings (name, fee, paid) values (:name, :fee, :paid)\", amina)\n  on DatabaseFailed -> 0\n\
say \"added {added}\"\n\
owing = unpaid()\n  on DatabaseFailed -> say \"can't read\"\n  on Invalid -> say \"bad rows\"\n\
say sum fee of owing\n\
bad = query(\"data/shop.db\", \"select * from bookingz\")\n  on DatabaseFailed -> say \"x\"\n";

#[test]
fn a_database_saves_rows_and_reads_them_back_as_a_type() {
    let dir = std::env::temp_dir().join(format!("quill-cli-db-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shop.quill"), SHOP).unwrap();
    let first = quill_in(&dir, &["run", "shop.quill"]);
    assert_eq!(stdout(&first), "added 1\n1500.50 USD\n");
    // A mistake in the SQL stops the program and says what SQLite said.
    assert!(stderr(&first).contains("no such table: bookingz"));
    // The name is unique, so the second run can't add Amina again: DatabaseFailed.
    let second = quill_in(&dir, &["run", "shop.quill"]);
    assert_eq!(stdout(&second), "added 0\n1500.50 USD\n");
    assert!(dir.join("data/shop.db").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_database_call_inside_a_calculation_in_a_transaction_rolls_back() {
    let dir = std::env::temp_dir().join(format!("quill-cli-tx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tx.quill"), "bring db\npermit read \"data\"\npermit write \"data\"\n\nmade = change(\"data/t.db\", \"create table if not exists t (id integer primary key, n integer unique)\")\n  on DatabaseFailed -> say \"no db\"\n\nfn save(list_of: list of number) -> number\n  var count = 0\n  transaction \"data/t.db\"\n    for n in list_of\n      set count = count + change(\"data/t.db\", \"insert into t (n) values (:n)\", record n = n)\n  on DatabaseFailed why -> return 100 + count\n  return count\n\nsay 1000 + save(list 1, 2, 3)\nsay 1000 + save(list 4, 2, 5)\nrows = query(\"data/t.db\", \"select count(*) as n from t\")\n  on DatabaseFailed -> say \"x\"\nsay rows\n").unwrap();
    let output = quill_in(&dir, &["run", "tx.quill"]);
    // The second save fails at its third insert: every insert of it is undone, the
    // count it had set stays, and 1000 + ... still adds the right numbers.
    assert_eq!(
        stdout(&output),
        "1003\n1101\n[{\"n\":3}]\n",
        "{}",
        stderr(&output)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failure_of_the_call_read_with_as_reaches_its_on_and_try() {
    // Before, a missing file under `as` stopped with an internal mistake.
    let source = "permit read \".\"\n\ntype P\n  x: number\n\n\
fn load() -> P\n  fails FileMissing, Invalid\n  return try read_file(\"nope.json\") as P\n\n\
p = read_file(\"nope.json\") as P\n  on Invalid -> P x = 0\n  on FileMissing -> P x = 9\nsay p.x\n\
q = load()\n  on FileMissing -> say \"no file\"\n  on Invalid -> say \"bad\"\n";
    let output = run_program(source);
    assert_eq!(
        stdout(&output),
        "9\nno file\n",
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn a_record_inside_a_call_still_lets_on_follow() {
    let source = "type B\n  n: number\n\nfn f(b: B) -> number\n  fails Nope\n  return b.n\n\n\
x = f(B n = 4)\n  on Nope -> 0\nsay x\n";
    let output = run_program(source);
    assert_eq!(stdout(&output), "4\n", "stderr: {}", stderr(&output));
}

const CLOCK: &str = "say today\nsay today in \"Asia/Dubai\"\nsay now in \"Asia/Dubai\"\n\
show = time \"2026-12-05 20:00\" in \"Asia/Dubai\"\nsay show in \"Europe/London\"\n\
say show.weekday\nsay date \"2026-01-31\" + 1 month\nsay show - 90 minutes\n\
say days between today and date \"2026-12-25\"\nsay hours between now and show\n\
weeks = 2\nsay today + weeks weeks\n\
say replace \"-\" with \" \" in \"a-b\"\n\
type Offer\n  name: text\n  ends: time\n  starts_on: date\n\
o = \"\\{\\\"name\\\": \\\"Dinner\\\", \\\"ends\\\": \\\"2026-12-06T22:00:00+04:00\\\", \\\"starts_on\\\": \\\"2026-12-01\\\"\\}\" as Offer\n  on Invalid -> say \"bad\"\n\
say json(o)\noffers = list o\nsay count of offers where ends > now\n";

#[test]
fn dates_and_times_follow_the_fixed_clock_and_zones() {
    let output = run_with_settings(CLOCK, &[("QUILL_NOW", "2026-12-04T22:00:00Z".to_string())]);
    assert_eq!(
        stdout(&output),
        // 22:00 in UTC is already the 5th in Dubai.
        "2026-12-04\n2026-12-05\n2026-12-05 02:00 Asia/Dubai\n2026-12-05 16:00 Europe/London\n\
Saturday\n2026-02-28\n2026-12-05 18:30 Asia/Dubai\n21\n18\n2026-12-18\na b\n\
{\"name\":\"Dinner\",\"ends\":\"2026-12-06T18:00:00+00:00\",\"starts_on\":\"2026-12-01\"}\n1\n",
        "stderr: {}",
        stderr(&output)
    );
    let wrong = run_with_settings("say now\n", &[("QUILL_NOW", "soon".to_string())]);
    assert!(stderr(&wrong).contains("QUILL_NOW is \"soon\""));
}

#[test]
fn dates_and_times_are_saved_in_a_database_and_read_back() {
    let source = "bring db\npermit read \"data\"\npermit write \"data\"\n\n\
type Show\n  name: text\n  starts: time\n  on_sale: date\n\n\
made = change(\"data/s.db\", \"create table shows (name text, starts text, on_sale text)\")\n  on DatabaseFailed -> 0\n\
gala = Show name = \"Gala\", starts = time \"2026-12-05 20:00\" in \"Asia/Dubai\", on_sale = date \"2026-11-01\"\n\
added = change(\"data/s.db\", \"insert into shows values (:name, :starts, :on_sale)\", gala)\n  on DatabaseFailed -> 0\n\
shows = query(\"data/s.db\", \"select * from shows\") as list of Show\n  on DatabaseFailed -> say \"no\"\n  on Invalid -> say \"bad\"\n\
first = shows at 1\nsay first.starts in \"Asia/Dubai\"\nsay first.on_sale\n";
    let output = run_program(source);
    assert_eq!(
        stdout(&output),
        "2026-12-05 20:00 Asia/Dubai\n2026-11-01\n",
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn a_service_can_keep_its_routes_in_brought_files() {
    let dir = std::env::temp_dir().join(format!("quill-cli-modules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bookings")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "bookings/types.quill",
        "type Booking\n  venue: text\n  guests: number where 1..500\n",
    );
    write(
        "bookings/rules.quill",
        "bring \"types.quill\"\n\n--- example: seats_left(Booking venue = \"Hall\", guests = 120) == 380\n\
         fn seats_left(booking: Booking) -> number\n  return 500 - booking.guests\n",
    );
    write(
        "bookings/routes.quill",
        "bring web\nbring \"rules.quill\"\n\nroute POST \"/bookings\"\n  booking = request.body as Booking\n\
         \x20   on Invalid -> respond 400, \"That isn't a booking.\"\n  respond 201, record seats_left = seats_left(booking)\n",
    );
    write(
        "server.quill",
        "bring web\nbring \"bookings/routes.quill\"\nallow origin \"https://kopsala.app\"\n\n\
         route GET \"/health\"\n  respond 200, \"ok\"\n",
    );
    let checked = quill_in(&dir, &["check", "server.quill"]);
    assert!(checked.status.success(), "stderr: {}", stderr(&checked));
    let tested = quill_in(&dir, &["test", "bookings"]);
    assert!(tested.status.success(), "stderr: {}", stderr(&tested));

    // The program you run says bring web too.
    write("plain.quill", "bring \"bookings/routes.quill\"\n");
    let plain = quill_in(&dir, &["check", "plain.quill"]);
    assert!(stderr(&plain).contains("plain.quill serves it, so plain.quill needs bring web too"));

    // So does the file that writes the route.
    write(
        "bookings/bare.quill",
        "route GET \"/x\"\n  respond 200, \"x\"\n",
    );
    write("bare.quill", "bring web\nbring \"bookings/bare.quill\"\n");
    let bare = quill_in(&dir, &["check", "bare.quill"]);
    assert!(
        stderr(&bare).contains("bookings/bare.quill writes route GET /x, so it needs bring web")
    );

    // One route for each method and path, across files.
    write("twice.quill", "bring web\nbring \"bookings/routes.quill\"\n\nroute POST \"/bookings\"\n  respond 200, \"x\"\n");
    let twice = quill_in(&dir, &["check", "twice.quill"]);
    assert!(
        stderr(&twice).contains("route POST /bookings is already written in bookings/routes.quill")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_finds_a_broken_contract_in_a_brought_file() {
    let dir = std::env::temp_dir().join(format!("quill-early-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("bank.quill"),
        "fn withdraw(balance: USD, amount: USD) -> USD\n  ensure result >= 0 USD\n  return balance - amount\n",
    )
    .unwrap();
    let main = dir.join("main.quill");
    std::fs::write(
        &main,
        "bring bank\nsay \"started\"\nsay withdraw(10 USD, 30 USD)\n",
    )
    .unwrap();
    for command in ["check", "run"] {
        let output = quill(&[command, main.to_str().unwrap()]);
        assert_reported_problem(&output);
        assert_eq!(stdout(&output), "", "nothing should run");
        let shown = stderr(&output);
        assert!(shown.contains("Problem on line 2 of"), "{shown}");
        assert!(shown.contains("bank.quill"), "{shown}");
        assert!(shown.contains("trying the call on line 3 of"), "{shown}");
        assert!(shown.contains("main.quill"), "{shown}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn explain_keeps_problems_in_brought_files_apart() {
    let dir = std::env::temp_dir().join(format!("quill-explain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.quill");
    let explain = |line: usize| stdout(&quill(&["explain", &format!("{}:{line}", main.display())]));

    // The mistake is on line 2 of the brought file, not line 2 of the program.
    std::fs::write(&main, "bring bank\nsay \"started\"\n").unwrap();
    std::fs::write(
        dir.join("bank.quill"),
        "fn fee() -> number\n  return ghost\n",
    )
    .unwrap();
    assert!(!explain(2).contains("ghost"), "{}", explain(2));

    // The contract is in the brought file, and the call that breaks it is here.
    std::fs::write(
        dir.join("bank.quill"),
        "fn withdraw(balance: USD, amount: USD) -> USD\n  ensure result >= 0 USD\n  return balance - amount\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "bring bank\nsay \"started\"\nsay withdraw(10 USD, 30 USD)\n",
    )
    .unwrap();
    assert!(!explain(2).contains("ensures"), "{}", explain(2));
    assert!(explain(3).contains("result is -20 USD"), "{}", explain(3));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Sends every request on to `target`, and counts how many it got.
fn sends_on_to(target: String) -> u16 {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                line.clear();
            }
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
    });
    port
}

#[test]
fn a_request_is_sent_on_only_to_a_permitted_host() {
    let end = serve("200 OK", "the end");
    let first = sends_on_to(format!("http://localhost:{end}/next"));
    let program = |permits: &str| {
        format!(
            "bring http\npermit net \"127.0.0.1\"\n{permits}\n\
             answer = fetch(\"http://127.0.0.1:{first}/\")\n  on NetworkDown why -> say why\n\
             say answer.body\n"
        )
    };
    let refused = run_program(&program("-- nothing more"));
    let text = stderr(&refused);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert!(
        text.contains("sent the request on to localhost")
            && text.contains("permit net \"localhost\""),
        "{text}"
    );
    let allowed = run_program(&program("permit net \"localhost\""));
    assert_eq!(stdout(&allowed), "the end\n", "{}", stderr(&allowed));
}

#[test]
fn a_request_sent_on_in_a_circle_is_network_down() {
    let circle = sends_on_to("/again".to_string());
    let output = run_program(&format!(
        "bring http\npermit net \"127.0.0.1\"\n\
         answer = fetch(\"http://127.0.0.1:{circle}/\")\n  on NetworkDown why -> say why\n"
    ));
    assert!(
        stdout(&output).contains("sent on more than 5 times"),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
}

#[test]
fn an_address_cannot_hide_its_host_from_a_permit() {
    let port = serve("200 OK", "reached");
    let output = run_program(&format!(
        "bring http\npermit net \"example.invalid\"\n\
         var hidden = \"http://127.0.0.1:{port}\\\\@example.invalid/\"\n\
         answer = fetch(hidden)\n  on NetworkDown why -> say why\nsay answer.body\n"
    ));
    assert!(!output.status.success(), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("permit net \"127.0.0.1\""),
        "{}",
        stderr(&output)
    );
}

#[test]
fn callers_that_send_nothing_do_not_hold_the_workers() {
    use std::io::Write;
    with_web_server_env(
        "bring web\nroute POST \"/data\"\n  respond 200, request.body\n\
         route GET \"/fast\"\n  respond 200, \"fast\"\n",
        &[("QUILL_WORKERS", "2")],
        |port, _| {
            let quiet: Vec<_> = (0..20)
                .map(|_| {
                    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    write!(
                        stream,
                        "POST /data HTTP/1.1\r\nHost: x\r\nContent-Length: 5000\r\n\r\nabc"
                    )
                    .unwrap();
                    stream
                })
                .collect();
            std::thread::sleep(std::time::Duration::from_millis(300));
            let started = std::time::Instant::now();
            let fast = http_exchange(
                port,
                "GET /fast HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            );
            assert!(fast.ends_with("fast"), "{fast}");
            assert!(started.elapsed() < std::time::Duration::from_secs(2));
            drop(quiet);
        },
    );
}

#[test]
fn a_route_that_never_stops_calling_itself_is_answered_500() {
    with_web_server(
        "bring web\nfn deep(n: number) -> number\n  return deep(n + 1) + 1\n\
         route GET \"/deep\"\n  respond 200, deep(1)\n\
         route GET \"/fast\"\n  respond 200, \"fast\"\n",
        |port, _| {
            let get = |path: &str| {
                http_exchange(
                    port,
                    &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
                )
            };
            assert!(get("/deep").starts_with("HTTP/1.1 500"));
            assert!(get("/fast").ends_with("fast"));
        },
    );
}

#[cfg(unix)]
#[test]
fn a_server_asked_to_stop_answers_the_requests_it_has() {
    use std::io::Read;
    let upstream = slow_upstream(2);
    let source = format!(
        "bring web\nbring http\npermit net \"127.0.0.1\"\n\
         route GET \"/slow\"\n  answer = fetch(\"http://127.0.0.1:{upstream}/wait\")\n    on NetworkDown -> respond 500, \"down\"\n  respond 200, answer.body\n"
    );
    with_web_server(&source, |port, server| {
        // A connection that never asks anything must not keep the server open.
        let silent = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let asked = send_later(port, "/slow");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let id = server.id().to_string();
        assert!(Command::new("kill")
            .args(["-TERM", &id])
            .status()
            .unwrap()
            .success());
        let reply = asked.join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.ends_with("slow"), "{reply}");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let status = loop {
            if let Some(status) = server.try_wait().unwrap() {
                break status;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the server didn't stop"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert!(status.success(), "{status}");
        drop(silent);
        let mut text = String::new();
        let _ = server.stdout.take().unwrap().read_to_string(&mut text);
        assert!(
            text.contains("Stopping. Finishing 1 request first."),
            "{text}"
        );
        assert!(text.ends_with("Stopped.\n"), "{text}");
    });
}

#[test]
fn an_answer_that_is_cut_off_is_network_down() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\nonly this"
            );
        }
    });
    let output = run_program(&format!(
        "bring http\npermit net \"127.0.0.1\"\n\
         answer = fetch(\"http://127.0.0.1:{port}/\")\n  on NetworkDown why -> say why\n\
         say \"it worked\"\n"
    ));
    let said = stdout(&output);
    assert!(
        said.contains("the answer from 127.0.0.1") && said.contains("couldn't be read"),
        "{said}{}",
        stderr(&output)
    );
    assert!(!said.contains("it worked"), "{said}");
}

#[test]
fn format_tidies_files_and_leaves_unreadable_ones_alone() {
    let dir = std::env::temp_dir().join(format!("quill-format-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();

    write("shop.quill", "x=1+2\nsay   x\n");
    let output = quill(&["format", &path("shop.quill")]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).starts_with("Formatted "));
    assert_eq!(read("shop.quill"), "x = 1 + 2\nsay x\n");
    let output = quill(&["format", &path("shop.quill")]);
    assert!(stdout(&output).contains("already has the standard layout"));

    write("inner/loop.quill", "for i in 1..2\n    say i\n");
    write("open.quill", "say   \"open\n");
    write("notes.txt", "x=1");
    let output = quill(&["format", &dir.to_string_lossy()]);
    assert!(!output.status.success());
    assert!(stdout(&output)
        .contains("1 file formatted, 1 already tidy, 1 left alone because of a problem."));
    assert!(stderr(&output).contains("never ends"));
    assert_eq!(read("inner/loop.quill"), "for i in 1..2\n  say i\n");
    assert_eq!(read("open.quill"), "say   \"open\n");
    assert_eq!(read("notes.txt"), "x=1");
    std::fs::remove_dir_all(&dir).unwrap();

    let output = quill(&["format"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("quill format ."));
    let output = quill(&["fmt", "shop.quill"]);
    assert!(stderr(&output).contains("quill format shop.quill"));
}
