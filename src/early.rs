//! Contracts tested before the program runs.
//!
//! A function can't see names made outside it, so a call whose arguments are all
//! written values, like `withdraw(10 USD, 30 USD)`, does the same thing every time.
//! Quill tries each of those calls once the program is compiled, and reports a
//! `require`, `ensure` or `where` that it breaks. The trial runs on the same virtual
//! machine as the program, so both always agree. It has no effects: it stops at
//! anything that prints, waits, or reads something outside the call (see `vm::Trial`),
//! and it gives up on a call that works for long. What it can't decide is tested while
//! the program runs, as before.

use crate::bring::File;
use crate::compiler::{Chunk, Op};
use crate::diagnostic::{Diagnostic, Span};
use crate::vm;

/// How much work one call may do before the trial gives up on it.
const WORK_PER_CALL: u64 = 10_000;
/// How much work all the trials of a program may do, so checking stays quick enough
/// to run as someone types.
const WORK_PER_PROGRAM: u64 = 1_000_000;

/// Every contract broken by a call made of written values.
pub fn broken_contracts(chunk: &Chunk, files: &[File]) -> Vec<Diagnostic> {
    if chunk.contracts.is_empty() {
        return Vec::new();
    }
    let mut trial = chunk.clone();
    let mut work_left = WORK_PER_PROGRAM;
    let mut found: Vec<Diagnostic> = Vec::new();
    let mut problems = Vec::new();
    // Functions first, so a mistake written inside one is blamed on the call there.
    let bodies = chunk
        .functions
        .iter()
        .map(|function| (&function.code, &function.spans))
        .chain([(&chunk.code, &chunk.spans)]);
    for (code, spans) in bodies {
        let targets = jump_targets(code);
        for (at, op) in code.iter().enumerate() {
            let Op::Call(index) = op else { continue };
            let Some(function) = chunk.functions.get(*index) else {
                continue;
            };
            let Some(start) = written_call(chunk, code, at, function.arity) else {
                continue;
            };
            // A jump into the middle means a value depends on a `when` or an `and`.
            if targets.iter().any(|&to| to > start && to <= at) {
                continue;
            }
            let (Some(call), Some(places), Some(&place)) =
                (code.get(start..=at), spans.get(start..=at), spans.get(at))
            else {
                continue;
            };
            trial.code = call.to_vec();
            trial.spans = places.to_vec();
            trial.slot_count = 0;
            let allowed = WORK_PER_CALL.min(work_left);
            let (broken, used) = vm::try_call(&trial, allowed);
            work_left = work_left.saturating_sub(used);
            if let Some(problem) = broken {
                if !found.contains(&problem) {
                    problems.push(explained(&problem, place, files));
                    found.push(problem);
                }
            }
            if work_left == 0 {
                return problems;
            }
        }
    }
    problems
}

/// The broken contract, saying which call showed it.
fn explained(problem: &Diagnostic, call: Span, files: &[File]) -> Diagnostic {
    let mut problem = problem.clone();
    let line = call.line;
    let same_file = problem.file == call.file;
    let tried = if same_file
        && problem
            .message
            .contains(&format!("\nThe call on line {line} gave "))
    {
        "that call".to_string()
    } else {
        match files.get(call.file) {
            Some(file) if !same_file => format!("the call on line {line} of {}", file.path),
            _ => format!("the call on line {line}"),
        }
    };
    problem.message.push_str(&format!(
        "\nQuill found this by trying {tried} before running the program."
    ));
    problem
}

/// Where the arguments of the call at `at` begin, when they are all written values and
/// calculations with them.
fn written_call(chunk: &Chunk, code: &[Op], at: usize, arity: usize) -> Option<usize> {
    let mut needed = arity;
    let mut start = at;
    while needed > 0 {
        start = start.checked_sub(1)?;
        needed = needed - 1 + values_used(chunk, *code.get(start)?)?;
    }
    Some(start)
}

/// How many values an instruction takes to make one, or `None` when what it makes
/// isn't worked out from written values alone.
fn values_used(chunk: &Chunk, op: Op) -> Option<usize> {
    match op {
        Op::Constant(_) | Op::MakeMissing => Some(0),
        Op::Negate | Op::Not | Op::WrapFound => Some(1),
        Op::Add
        | Op::Subtract
        | Op::Multiply
        | Op::Divide
        | Op::Remainder
        | Op::Compare(_)
        | Op::Convert(_) => Some(2),
        Op::List(count) | Op::Join(count) | Op::Clock { count, .. } => Some(count),
        Op::Record(index) => chunk.records.get(index).map(Vec::len),
        _ => None,
    }
}

fn jump_targets(code: &[Op]) -> Vec<usize> {
    code.iter()
        .filter_map(|op| match op {
            Op::Jump(to) | Op::JumpIfFalse(to) | Op::MatchFound(to) | Op::OnFail(_, to) => {
                Some(*to)
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::diagnostic::Diagnostic;

    const WITHDRAW: &str = "\
fn withdraw(balance: USD, amount: USD) -> USD
  require amount > 0 USD
  ensure result >= 0 USD
  return balance - amount
";

    fn problems(source: &str) -> Vec<Diagnostic> {
        crate::compile_source(source).err().unwrap_or_default()
    }

    fn problem(source: &str) -> Diagnostic {
        let mut found = problems(source);
        assert_eq!(found.len(), 1, "{found:?}");
        found.remove(0)
    }

    #[test]
    fn a_broken_ensure_is_found_before_running() {
        let found = problem(&format!("{WITHDRAW}say withdraw(10 USD, 30 USD)\n"));
        assert_eq!(found.line, 3);
        assert_eq!(
            found.message,
            "withdraw ensures result >= 0 USD, but result is -20 USD.\n\
             The mistake is inside withdraw: it was about to give back a value \
             that breaks its own ensure.\n\
             Quill found this by trying the call on line 5 before running the program."
        );
    }

    #[test]
    fn a_broken_require_is_found_before_running() {
        let found = problem(&format!("{WITHDRAW}say withdraw(100 USD, -5 USD)\n"));
        assert_eq!(found.line, 2);
        assert!(
            found.message.ends_with(
                "Check the value before calling withdraw.\n\
                 Quill found this by trying that call before running the program."
            ),
            "{}",
            found.message
        );
    }

    #[test]
    fn calls_that_keep_their_contracts_are_fine() {
        let source = format!("{WITHDRAW}say withdraw(100 USD, 30 USD)\n");
        assert!(problems(&source).is_empty());
    }

    #[test]
    fn every_broken_call_is_reported_once() {
        let source = format!(
            "{WITHDRAW}say withdraw(10 USD, 30 USD)\nsay withdraw(10 USD, 30 USD)\n\
             say withdraw(10 USD, 40 USD)\nsay withdraw(1 USD, 0 USD)\n"
        );
        assert_eq!(problems(&source).len(), 3);
    }

    #[test]
    fn calculations_lists_and_records_of_written_values_are_tried() {
        let sum = problem(&format!(
            "{WITHDRAW}say withdraw(5 USD * 2, 10 USD + 1 USD)\n"
        ));
        assert!(sum.message.contains("result is -1 USD"), "{}", sum.message);
        let list = "fn top(scores: list of number) -> number\n  require count of scores > 1\n  return scores at 1\nsay top(list 4)\n";
        assert_eq!(problem(list).line, 2);
        let range =
            "fn book(guests: number where 1..500) -> number\n  return guests\nsay book(300 + 300)\n";
        assert!(problem(range).message.contains("guests is 600"));
    }

    #[test]
    fn values_known_only_while_running_are_left_for_then() {
        for call in [
            "amount = 30 USD\nsay withdraw(10 USD, amount)\n",
            "for n in 1..2\n  say withdraw(10 USD, 30 USD * n)\n",
        ] {
            assert!(problems(&format!("{WITHDRAW}{call}")).is_empty(), "{call}");
        }
    }

    #[test]
    fn a_value_chosen_by_a_condition_is_not_guessed() {
        let source = "fn sure(yes: true/false) -> true/false\n  require yes\n  return yes\n\
                      open = true\nsay sure(open or false)\n";
        assert!(problems(source).is_empty(), "{:?}", problems(source));
    }

    #[test]
    fn a_mistake_inside_a_function_is_blamed_on_the_call_there() {
        let source =
            format!("{WITHDRAW}fn demo() -> USD\n  return withdraw(10 USD, 30 USD)\nsay demo()\n");
        assert!(problem(&source).message.contains("the call on line 6 "));
    }

    #[test]
    fn a_contract_broken_further_in_is_found() {
        let source = format!(
            "{WITHDRAW}fn pay(amount: USD) -> USD\n  return withdraw(10 USD, amount)\nsay pay(30 USD)\n"
        );
        let found = problem(&source);
        assert_eq!(found.line, 3);
        assert!(found.message.contains("the call on line 7 "));
    }

    #[test]
    fn a_require_is_tried_even_when_the_function_does_more() {
        let source = "fn repeat(n: number)\n  require n > 0\n  say \"hi\"\nrepeat(0)\nrepeat(1)\n";
        assert_eq!(problem(source).line, 2);
    }

    #[test]
    fn the_trial_stops_at_anything_outside_the_call() {
        // Each ensure is false, but only after something the trial must not do.
        for body in [
            "  say \"hi\"\n",
            "  x = random 1..6\n",
            "  x = today\n",
            "  x = now\n",
            "  check 1 == 1\n",
        ] {
            let source = format!(
                "fn f(n: number) -> number\n  ensure result > n\n{body}  return n\nsay f(1)\n"
            );
            assert!(
                problems(&source).is_empty(),
                "{body}: {:?}",
                problems(&source)
            );
        }
    }

    #[test]
    fn a_failure_or_another_mistake_is_not_a_broken_contract() {
        let fails = "fn f(n: number) -> number\n  ensure result > 5\n  fails Small\n  when\n    n < 5 -> fail Small\n  return n\nx = f(1)\n  on Small -> 0\nsay x\n";
        assert!(problems(fails).is_empty(), "{:?}", problems(fails));
        let divides = "fn f(n: number) -> number\n  ensure result > 5\n  return 1 / n\nsay f(0)\n";
        assert!(problems(divides).is_empty());
    }

    #[test]
    fn long_work_is_given_up_quickly() {
        let started = std::time::Instant::now();
        for body in [
            "  for i in 1..1000000000000\n    set t = t + \"a\"\n",
            "  for i in 1..1000\n    set t = \"{t}{t}\"\n",
            "  parts = split 1 USD into 100000000000\n",
        ] {
            let source = format!(
                "fn f(n: number) -> number\n  ensure result > n\n  var t = \"a\"\n{}  return n\nsay f(1)\n",
                body.replace("set t = t + \"a\"", "set t = \"{t}a\"")
            );
            assert!(problems(&source).is_empty(), "{:?}", problems(&source));
        }
        let forever = "fn f(n: number) -> number\n  require n > 0\n  return f(n + 1)\nsay f(1)\n";
        assert!(problems(forever).is_empty());
        assert!(started.elapsed().as_secs() < 5);
    }
}
