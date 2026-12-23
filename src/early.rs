//! Contracts tested before the program runs.
//!
//! A function can't see names made outside it, so a call whose arguments are all
//! written values, like `withdraw(10 USD, 30 USD)`, does the same thing every time. So
//! does one that reads names, when each is created once from written values and never
//! changed. A record of a type is tried the same way, for the ranges of its fields.
//! Quill tries each of those calls once the program is compiled, and reports a
//! `require`, `ensure` or `where` that it breaks. The trial runs on the same virtual
//! machine as the program, so both always agree. It has no effects: it stops at
//! anything that prints, waits, or reads something outside the call (see `vm::Trial`),
//! and it gives up on a call that works for long. What it can't decide is tested while
//! the program runs, as before.

use std::ops::Range;

use crate::bring::File;
use crate::compiler::{Chunk, Made, Op};
use crate::diagnostic::{Diagnostic, Span};
use crate::vm;

/// How much work one call may do before the trial gives up on it.
const WORK_PER_CALL: u64 = 10_000;
/// How much work all the trials of a program may do, so checking stays quick enough
/// to run as someone types.
const WORK_PER_PROGRAM: u64 = 1_000_000;
/// How many names one call may depend on.
const MOST_NAMES: usize = 100;

/// A contract broken by a call Quill tried.
pub struct Broken {
    /// The problem, on the line of the contract.
    pub problem: Diagnostic,
    /// The call, or the record, that was tried.
    pub tried: Span,
}

/// Every contract broken by a call made of written values.
pub fn broken_contracts(chunk: &Chunk, files: &[File]) -> Vec<Broken> {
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
        .map(|function| Body {
            chunk,
            code: &function.code,
            made: &function.made,
            jumps: jumps(&function.code),
            slot_count: function.slot_count,
            params: function.arity,
        })
        .zip(chunk.functions.iter().map(|function| &function.spans))
        .chain([(
            Body {
                chunk,
                code: &chunk.code,
                made: &chunk.made,
                jumps: jumps(&chunk.code),
                slot_count: chunk.slot_count,
                params: 0,
            },
            &chunk.spans,
        )]);
    for (body, spans) in bodies {
        let names = body.written_names();
        for (at, op) in body.code.iter().enumerate() {
            let (tried, needed) = match op {
                Op::Call(index) => match chunk.functions.get(*index) {
                    Some(function) => (Tried::Call, function.arity),
                    None => continue,
                },
                Op::Load(_) if body.made_at(at).is_some() => (Tried::Record, 1),
                _ => continue,
            };
            // A record is worked out by the instructions that end here. A call comes
            // after the ones that work out its arguments.
            let from = if tried == Tried::Record { at + 1 } else { at };
            let Some(start) = body.written(from, needed) else {
                continue;
            };
            let Some(parts) = body.with_names(&names, start..at + 1) else {
                continue;
            };
            // `when wanted <= balance` may be there to keep this very call from running.
            if parts.len() > 1 && body.may_be_skipped(at) {
                continue;
            }
            let Some(&place) = spans.get(at) else {
                continue;
            };
            trial.code.clear();
            trial.spans.clear();
            for part in parts {
                let moved_to = trial.code.len();
                let ops = body.code[part.clone()].iter();
                trial
                    .code
                    .extend(ops.map(|op| moved(*op, part.start, moved_to)));
                trial.spans.extend_from_slice(&spans[part]);
            }
            trial.slot_count = body.slot_count;
            let allowed = WORK_PER_CALL.min(work_left);
            let (broken, used) = vm::try_call(&trial, allowed);
            work_left = work_left.saturating_sub(used);
            if let Some(problem) = broken {
                if !found.contains(&problem) {
                    problems.push(Broken {
                        problem: explained(&problem, tried, place, files),
                        tried: place,
                    });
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

/// What a trial runs.
#[derive(Clone, Copy, PartialEq)]
enum Tried {
    /// `withdraw(10 USD, 30 USD)`.
    Call,
    /// `Booking venue = "Hall", guests = 300 * 2`.
    Record,
}

/// The broken contract, saying which call or record showed it.
fn explained(problem: &Diagnostic, tried: Tried, call: Span, files: &[File]) -> Diagnostic {
    let mut problem = problem.clone();
    let line = call.line;
    let same_file = problem.file == call.file;
    let tried = if tried == Tried::Record {
        // The problem is already on the line that makes the record.
        "that record".to_string()
    } else if same_file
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

/// The instructions of one function, or of the main program.
struct Body<'a> {
    chunk: &'a Chunk,
    code: &'a [Op],
    made: &'a [Made],
    /// Every jump, as where it is and where it goes.
    jumps: Vec<(usize, usize)>,
    slot_count: usize,
    /// The first slots are the parameters, which arrive with a value.
    params: usize,
}

impl Body<'_> {
    /// Where the instructions before `end` begin to work out the last `needed` values,
    /// when those are all written values, names, and calculations with them.
    fn written(&self, end: usize, mut needed: usize) -> Option<usize> {
        let mut start = end;
        while needed > 0 {
            start = start.checked_sub(1)?;
            // The tests of a record's fields come between the record and its use.
            if let Some(made) = self.made_at(start) {
                start = made.record;
            }
            needed = needed - 1 + values_used(self.chunk, *self.code.get(start)?)?;
        }
        // A jump in from outside means a value depends on a `when` or an `and`.
        let chosen = self
            .jumps
            .iter()
            .any(|&(from, to)| to > start && to <= end && !(start..end).contains(&from));
        (!chosen).then_some(start)
    }

    /// The record of a type that is ready once the instruction at `end` has run.
    fn made_at(&self, end: usize) -> Option<&Made> {
        let index = self.made.binary_search_by_key(&end, |made| made.end).ok()?;
        self.made.get(index)
    }

    /// For each slot, the instructions that create its value, when it is stored once,
    /// from written values.
    fn written_names(&self) -> Vec<Option<Range<usize>>> {
        let mut stores = vec![0usize; self.slot_count];
        let mut names = vec![None; self.slot_count];
        for (at, op) in self.code.iter().enumerate() {
            let (Op::Store(slot) | Op::Append(slot)) = *op else {
                continue;
            };
            if slot < self.params || slot >= self.slot_count {
                continue;
            }
            stores[slot] += 1;
            names[slot] = if stores[slot] == 1 {
                self.written(at, 1).map(|start| start..at + 1)
            } else {
                None
            };
        }
        names
    }

    /// `call`, after everything that creates the names it reads, in the order it was
    /// written. `None` when one of those names isn't made of written values.
    fn with_names(
        &self,
        names: &[Option<Range<usize>>],
        call: Range<usize>,
    ) -> Option<Vec<Range<usize>>> {
        let mut parts = vec![call];
        let mut next = 0;
        while let Some(part) = parts.get(next).cloned() {
            // Making a record keeps it, and each field it tests, in slots of its own.
            let mut own = Vec::new();
            for op in self.code.get(part)? {
                let slot = match op {
                    Op::Store(slot) => {
                        own.push(*slot);
                        continue;
                    }
                    Op::Load(slot) if !own.contains(slot) => *slot,
                    _ => continue,
                };
                let created = names.get(slot)?.clone()?;
                if !parts.contains(&created) {
                    if parts.len() > MOST_NAMES {
                        return None;
                    }
                    parts.push(created);
                }
            }
            next += 1;
        }
        // A name is created before it is read, so the order in the code is the right one.
        parts.sort_by_key(|part| part.start);
        Some(parts)
    }

    /// Whether the code before `at` can go past it, or leave first: a case of a `when`, a
    /// loop that may have nothing to walk, an earlier `return`, or an `on` line that stops.
    fn may_be_skipped(&self, at: usize) -> bool {
        let leaves = |op: &Op| matches!(op, Op::Return(_) | Op::Fail);
        self.code.iter().take(at).any(leaves)
            || self.jumps.iter().any(|&(from, to)| from < at && to > at)
    }
}

/// `op` from code that began at `start`, now that the code begins at `moved_to`. Only a
/// jump changes, and inside a trial each one stays within its own part.
fn moved(op: Op, start: usize, moved_to: usize) -> Op {
    let to = |to: usize| to.saturating_sub(start) + moved_to;
    match op {
        Op::Jump(target) => Op::Jump(to(target)),
        Op::JumpIfFalse(target) => Op::JumpIfFalse(to(target)),
        Op::MatchFound(target) => Op::MatchFound(to(target)),
        Op::OnFail(name, target) => Op::OnFail(name, to(target)),
        other => other,
    }
}

/// How many values an instruction takes to make one, or `None` when what it makes
/// isn't worked out from written values and names alone.
fn values_used(chunk: &Chunk, op: Op) -> Option<usize> {
    match op {
        Op::Constant(_) | Op::Load(_) | Op::MakeMissing => Some(0),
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

fn jumps(code: &[Op]) -> Vec<(usize, usize)> {
    code.iter()
        .enumerate()
        .filter_map(|(at, op)| match op {
            Op::Jump(to) | Op::JumpIfFalse(to) | Op::MatchFound(to) | Op::OnFail(_, to) => {
                Some((at, *to))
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
    fn a_name_created_in_a_loop_is_left_for_running() {
        assert!(problems(&format!(
            "{WITHDRAW}for n in 1..3\n  wanted = 30 USD\n  when\n    n > 5 -> say withdraw(10 USD, wanted)\n"
        ))
        .is_empty());
    }

    #[test]
    fn a_number_that_isnt_whole_is_found_before_running() {
        let half = "fn half(n: whole number) -> whole number\n  return n / 2\n";
        assert!(problems(&format!("{half}n = 4\nsay half(n)\n")).is_empty());
        let found = problem(&format!("{half}n = 5\nsay half(n)\n"));
        assert_eq!(found.line, 2);
        assert!(found
            .message
            .starts_with("half gives back a whole number, but result is 2.5."));
        assert!(found.message.ends_with(
            "Quill found this by trying the call on line 4 before running the program."
        ));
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
            "var amount = 30 USD\nset amount = 5 USD\nsay withdraw(10 USD, amount)\n",
            "for amount in list 5 USD, 30 USD\n  say withdraw(10 USD, amount)\n",
            "fn wanted() -> USD\n  return 30 USD\namount = wanted()\nsay withdraw(10 USD, amount)\n",
            "fn pay(amount: USD) -> USD\n  left = amount\n  return withdraw(10 USD, left)\nsay pay(5 USD)\n",
            "fn pay(amount: maybe USD)\n  when amount\n    found a -> say withdraw(10 USD, a)\n    missing -> say 1\npay(found 5 USD)\n",
            "for n in 1..2\n  say withdraw(10 USD, 30 USD * n)\n",
        ] {
            assert!(problems(&format!("{WITHDRAW}{call}")).is_empty(), "{call}");
        }
    }

    #[test]
    fn names_that_never_change_are_followed() {
        for call in [
            "amount = 30 USD\nsay withdraw(10 USD, amount)\n",
            "var amount = 30 USD\nsay withdraw(10 USD, amount)\n",
            "balance = 10 USD\nfee = 5 USD\namount = balance + fee\nsay \"hi\"\nsay withdraw(balance, amount)\n",
            "fn demo() -> USD\n  amount = 30 USD\n  return withdraw(10 USD, amount)\nsay demo()\n",
            "amount = 30 USD\nwhen\n  amount > 50 USD -> say 1\n  else -> say 2\nsay withdraw(10 USD, amount)\n",
        ] {
            let found = problem(&format!("{WITHDRAW}{call}"));
            assert_eq!(found.line, 3, "{call}");
        }
    }

    #[test]
    fn a_changed_name_is_not_guessed_wherever_it_changes() {
        for call in [
            "var amount = 30 USD\nwhen\n  1 > 0 -> set amount = 5 USD\nsay withdraw(10 USD, amount)\n",
            "var amount = 30 USD\nfor n in 1..2\n  set amount = 5 USD\n  say withdraw(10 USD, amount)\n",
        ] {
            assert!(problems(&format!("{WITHDRAW}{call}")).is_empty(), "{call}");
        }
        let list =
            "fn many(items: list of number) -> number\n  require count of items > 1\n  return 1\n\
                    var items = list 1\nadd 2 to items\nsay many(items)\n";
        assert!(problems(list).is_empty(), "{:?}", problems(list));
        let field = "type Box\n  size: number\nfn open(b: Box) -> number\n  require b.size > 1\n  return 1\n\
                     var b = record size = 1\nset b.size = 2\nsay open(b)\n";
        assert!(problems(field).is_empty(), "{:?}", problems(field));
    }

    #[test]
    fn a_call_kept_from_running_is_not_a_mistake() {
        for call in [
            "when\n  b >= a -> say withdraw(b, a)\n  else -> say \"no\"\n",
            "when\n  a > b -> say \"no\"\n  else -> say withdraw(b, a)\n",
            "left = when\n  b >= a -> withdraw(b, a)\n  else -> 0 USD\nsay left\n",
            "say b >= a and withdraw(b, a) > 1 USD\n",
            "for n in 1..0\n  say withdraw(b, a)\n",
            "fn fits(b: USD, a: USD) -> number\n  fails TooMuch\n  when\n    a > b -> fail TooMuch\n  return 1\nok = fits(b, a)\n  on TooMuch -> say \"no\"\nsay withdraw(b, a)\n",
        ] {
            let source = format!("{WITHDRAW}b = 10 USD\na = 30 USD\n{call}");
            assert!(problems(&source).is_empty(), "{call}: {:?}", problems(&source));
        }
        let early = format!(
            "{WITHDRAW}fn demo() -> USD\n  b = 10 USD\n  a = 30 USD\n  when\n    a > b -> return 0 USD\n  return withdraw(b, a)\nsay demo()\n"
        );
        assert!(problems(&early).is_empty(), "{:?}", problems(&early));
    }

    #[test]
    fn a_name_whose_value_was_chosen_is_not_guessed() {
        let when = format!(
            "{WITHDRAW}open = 1\namount = when\n  open > 5 -> 30 USD\n  else -> 5 USD\nsay withdraw(10 USD, amount)\n"
        );
        assert!(problems(&when).is_empty(), "{:?}", problems(&when));
        let on = format!(
            "{WITHDRAW}fn find() -> USD\n  fails Lost\n  return 5 USD\namount = find()\n  on Lost -> 30 USD\nsay withdraw(10 USD, amount)\n"
        );
        assert!(problems(&on).is_empty(), "{:?}", problems(&on));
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

    const BOOKING: &str = "\
type Booking
  venue: text
  guests: number where 1..500
fn fee(each: USD, b: Booking, most: USD) -> USD
  ensure result <= most
  return each * b.guests
";

    #[test]
    fn records_made_as_a_type_are_tried() {
        for (call, line) in [
            ("say fee(5 USD, (Booking venue = \"Hall\", guests = 90), 100 USD)\n", 5),
            ("hall = Booking venue = \"Hall\", guests = 90\nsay fee(5 USD, hall, 100 USD)\n", 5),
            ("size = 45\nhall = Booking venue = \"Hall\", guests = size * 2\nsay fee(5 USD, hall, 100 USD)\n", 5),
        ] {
            let source = format!("{BOOKING}{call}");
            let found = problem(&source);
            assert_eq!(found.line, line, "{call}");
            assert!(found.message.contains("result is 450 USD"), "{}", found.message);
        }
    }

    #[test]
    fn records_that_keep_every_rule_are_fine() {
        let source = format!(
            "{BOOKING}say fee(5 USD, (Booking venue = \"Hall\", guests = 9), 100 USD)\n\
             hall = Booking venue = \"Hall\", guests = 4 * 2\nsay fee(5 USD, hall, 100 USD)\n"
        );
        assert!(problems(&source).is_empty(), "{:?}", problems(&source));
    }

    #[test]
    fn a_record_outside_its_own_range_is_found_once() {
        for made in [
            "hall = Booking venue = \"Hall\", guests = 300 * 2\nsay fee(5 USD, hall, 100 USD)\n",
            "size = 600\nhall = Booking venue = \"Hall\", guests = size\n",
        ] {
            let found = problem(&format!("{BOOKING}{made}"));
            assert!(
                found
                    .message
                    .starts_with("A Booking takes guests from 1 through 500, but guests is 600.\n")
                    && found.message.ends_with(
                        "\nQuill found this by trying that record before running the program."
                    ),
                "{}",
                found.message
            );
        }
    }

    #[test]
    fn records_inside_lists_and_records_are_tried() {
        let list = format!(
            "{BOOKING}fn all(bs: list of Booking) -> number\n  ensure result < 100\n  return sum guests of bs\n\
             a = Booking venue = \"A\", guests = 60\nb = Booking venue = \"B\", guests = 70\nsay all(list a, b)\n"
        );
        assert!(problem(&list).message.contains("result is 130"));
        let nested = "type Room\n  seats: number where 1..50\ntype Hall\n  name: text\n  room: Room\n  fee: number where 1..9\n\
                      fn seats(h: Hall) -> number\n  ensure result < 10\n  return h.room.seats\n\
                      say seats(Hall name = \"A\", room = (Room seats = 20), fee = 3)\n";
        assert!(problem(nested).message.contains("result is 20"));
    }

    #[test]
    fn records_with_values_known_only_while_running_are_left_for_then() {
        for made in [
            "for n in 1..1\n  say fee(5 USD, (Booking venue = \"Hall\", guests = 90 * n), 1 USD)\n",
            "var hall = Booking venue = \"Hall\", guests = 90\nset hall.guests = 2\nsay fee(5 USD, hall, 100 USD)\n",
            "size = 600\nwhen\n  size <= 500 ->\n    hall = Booking venue = \"Hall\", guests = size\n    say hall.guests\n  else -> say \"too many\"\n",
        ] {
            let source = format!("{BOOKING}{made}");
            assert!(problems(&source).is_empty(), "{made}: {:?}", problems(&source));
        }
    }
}
