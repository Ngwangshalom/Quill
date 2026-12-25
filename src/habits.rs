//! Words people bring from other programming languages, and what Quill writes instead.
//! None of them is reserved, so a program may still use one as a name.

/// What to say about a line that starts with a word from another language: why it
/// doesn't work, and how Quill writes it. `None` for a word Quill knows nothing about.
pub fn statement_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "if" | "elif" | "elsif" | "elseif" => {
            "Quill has no if. It makes every decision with when.\n\
             Each case goes on its own line below when: the condition, ->, then what to do. \
             The last case can be else."
        }
        "switch" | "match" | "case" => {
            "Quill chooses between cases with when.\n\
             Each case goes on its own line below when: the condition, ->, then what to do. \
             The last case can be else."
        }
        "while" | "until" | "loop" => {
            "Quill has no while. It repeats with for, over a range or a list.\n\
             for i in 1..10 repeats ten times, and for hobby in hobbies walks a list. To repeat \
             until something happens, write a function that calls itself."
        }
        "foreach" => {
            "Quill repeats with for.\n\
             for hobby in hobbies walks a list, and for i in 1..10 counts."
        }
        "let" | "const" | "val" => {
            "Quill creates a value with only its name and =.\n\
             A value stays the same once it's created. Put var before the name when it has to \
             change later."
        }
        "def" | "function" | "func" | "fun" => {
            "Quill writes a function with fn.\n\
             Each parameter has a kind, and the kind it gives back goes after ->: \
             fn double(n: number) -> number. Its lines go below it, indented."
        }
        "import" | "include" | "use" | "using" | "from" => {
            "Quill brings in a module or another file with bring.\n\
             bring math adds Quill's math, and bring billing adds the file billing.quill next \
             to this one."
        }
        "print" | "println" | "printf" | "echo" | "puts" => {
            "Quill shows a value with say.\n\
             say takes one value and no brackets. To show several, put them inside one text: \
             say \"{name} is {age}\"."
        }
        "class" | "struct" | "interface" => {
            "Quill describes a record with type.\n\
             type Booking goes on its own line, and its fields go below it, indented, \
             like guests: number."
        }
        "enum" => {
            "Quill writes a set of choices with type.\n\
             type Status is one of pending, paid makes Status.pending and Status.paid."
        }
        _ => return None,
    })
}

/// Whether `word` shows a value in another language, like `print`.
pub fn shows(word: &str) -> bool {
    matches!(word, "print" | "println" | "printf" | "echo" | "puts")
}

/// Whether `word` stands for "no value" in another language.
pub fn means_missing(word: &str) -> bool {
    matches!(word, "null" | "nil" | "None" | "undefined")
}

/// `true` or `false` for the same word in other capitals.
pub fn truth(word: &str) -> Option<bool> {
    match word {
        "True" | "TRUE" => Some(true),
        "False" | "FALSE" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::check;
    use crate::diagnostic::Diagnostic;
    use crate::lexer::lex;
    use crate::parser::parse;

    /// The first problem in `source`, from any stage.
    fn first_problem(source: &str) -> Option<Diagnostic> {
        let program = match lex(source).and_then(|tokens| parse(&tokens)) {
            Ok(program) => program,
            Err(problem) => return Some(problem),
        };
        check(&program).err().map(|mut found| found.remove(0))
    }

    /// The program before the mistake, the mistake, what Quill says, what it suggests, and
    /// the lines below that make the suggestion a whole program.
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    );

    const SUGGESTED: &[Case] = &[
        (
            "x = 5\n",
            "if x > 3",
            "Quill has no if",
            "when\n  x > 3 -> say \"yes\"",
            "",
        ),
        (
            "x = 5\n",
            "if (x > 3)\n  say x",
            "Quill has no if",
            "when\n  x > 3 -> say \"yes\"",
            "",
        ),
        (
            "x = 5\n",
            "if (x > 3) say x",
            "Quill has no if",
            "when\n  x > 3 -> say \"yes\"",
            "",
        ),
        (
            "x = 5\n",
            "if x > 3:\n  say x",
            "Quill has no if",
            "when\n  x > 3 -> say \"yes\"",
            "",
        ),
        (
            "x = 5\n",
            "if x = 3",
            "Quill has no if",
            "when\n  x == 3 -> say \"yes\"",
            "",
        ),
        (
            "x = true\n",
            "if not x",
            "Quill has no if",
            "when\n  not x -> say \"yes\"",
            "",
        ),
        ("", "let x = 5", "only its name and =", "x = 5", ""),
        (
            "",
            "const x = \"a\"",
            "only its name and =",
            "x = \"a\"",
            "",
        ),
        ("", "import math", "with bring", "bring math", ""),
        ("", "use math", "with bring", "bring math", ""),
        ("", "print(\"hi\")", "with say", "say \"hi\"", ""),
        ("", "print \"hi\"", "with say", "say \"hi\"", ""),
        ("", "console.log(1 + 2)", "with say", "say 1 + 2", ""),
        (
            "xs = list 1, 2\n",
            "foreach x in xs",
            "repeats with for",
            "for x in xs",
            "\n  say x",
        ),
        (
            "xs = list 1, 2\n",
            "for i, x in xs",
            "for takes one name",
            "for x in xs",
            "\n  say x",
        ),
        (
            "xs = list 1, 2\n",
            "for x in xs:",
            "colon at the end",
            "for x in xs",
            "\n  say x",
        ),
        (
            "",
            "for i in 1..3:",
            "colon at the end",
            "for i in 1..3",
            "\n  say i",
        ),
        (
            "var x = 1\n",
            "x += 5",
            "Quill has no +=",
            "set x = x + 5",
            "",
        ),
        (
            "var x = 1\n",
            "set x -= 5",
            "Quill has no -=",
            "set x = x - 5",
            "",
        ),
        (
            "var x = 1\n",
            "x *= 2 + 3",
            "Quill has no *=",
            "set x = x * (2 + 3)",
            "",
        ),
        ("var x = 1\n", "x++", "Quill has no ++", "set x = x + 1", ""),
        (
            "",
            "# hello",
            "a comment with --, not with #",
            "-- hello",
            "",
        ),
        (
            "",
            "// hello",
            "a comment with --, not with //",
            "-- hello",
            "",
        ),
        ("", "say True", "true in small letters", "say true", ""),
        (
            "x = 5\n",
            "fn f(n: number where 1..5) -> number fails Bad, Worse",
            "fails goes on its own line",
            "fn f(n: number where 1..5) -> number\n  fails Bad, Worse",
            "\n  fail Bad",
        ),
        (
            "",
            "fn f(n: number): number",
            "after ->, not after a colon",
            "fn f(n: number) -> number",
            "\n  return n",
        ),
        (
            "",
            "fn f(n: number):",
            "colon at the end",
            "fn f(n: number)",
            "\n  say n",
        ),
        (
            "fn f(n: number) -> maybe number\n  ",
            "return n / 2",
            "n / 2 was found",
            "return found n / 2",
            "",
        ),
        (
            "fn f(n: number) -> maybe true/false\n  ",
            "return n > 2",
            "n > 2 was found",
            "return found (n > 2)",
            "",
        ),
        (
            "fn f(n: number) -> maybe number\n  ",
            "return null",
            "Quill has no null",
            "return missing",
            "",
        ),
        (
            "fn f(n: number) -> maybe number\n  ",
            "return",
            "needs a value after it",
            "return missing",
            "",
        ),
        (
            "fn f(n: number) -> text\n  ",
            "return",
            "needs a value after it",
            "return \"Hello\"",
            "",
        ),
    ];

    #[test]
    fn habits_from_other_languages_get_a_suggestion_that_works() {
        for (before, wrong, says, fixed, after) in SUGGESTED {
            let source = format!("{before}{wrong}\n");
            let problem = first_problem(&source).unwrap_or_else(|| panic!("no problem: {source}"));
            assert!(
                problem.message.contains(says),
                "{source}\n{}",
                problem.message
            );
            assert_eq!(problem.suggestion.as_deref(), Some(*fixed), "{source}");
            let repaired = format!("{before}{fixed}{after}\n");
            assert_eq!(first_problem(&repaired), None, "{repaired}");
        }
    }

    #[test]
    fn no_suggestion_when_quill_cannot_tell() {
        for (source, says) in [
            ("while true\n  say 1\n", "Quill has no while"),
            ("while(true)\n  say 1\n", "Quill has no while"),
            ("def f(x)\n  return x\n", "a function with fn"),
            ("import \"math\"\n", "with bring"),
            ("print(1, 2)\n", "with say"),
            ("class Booking\n", "with type"),
            ("x = null\n", "Quill has no null"),
            (
                "xs = list 1, 2\nsay sum of xs\n",
                "name of a field before of",
            ),
            (
                "xs = list 1, 2\nsay average of xs\n",
                "name of a field before of",
            ),
            (
                "xs = list 1, 2\nsay get of xs\n",
                "name of a field before of",
            ),
            ("xs = list 1, 2\nsay sum xs\n", "both a field and a list"),
            ("x = 5\nif (x > 3) {\n  say x\n}\n", "braces around lines"),
            (
                "delete \"a\" from names\n",
                "doesn't know what to do with delete",
            ),
        ] {
            let problem = first_problem(source).unwrap_or_else(|| panic!("no problem: {source}"));
            assert!(
                problem.message.contains(says),
                "{source}\n{}",
                problem.message
            );
            assert_eq!(problem.suggestion, None, "{source}");
        }
    }

    #[test]
    fn the_words_stay_free_as_names() {
        for source in [
            "if = 3\nsay if\n",
            "let = 1\nuse = 2\nsay let + use\n",
            "average = 3\nsay average\n",
            "null = 0\nsay null\n",
            "fn print(x: text)\n  say x\nprint(\"ok\")\n",
        ] {
            assert_eq!(first_problem(source), None, "{source}");
        }
        let record = first_problem("x = {\n").expect("a problem");
        assert!(record.message.contains("a record with the word record"));
    }
}
