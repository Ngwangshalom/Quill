//! The virtual machine: runs compiled bytecode.

use std::io::Write;
use std::time::{Duration, Instant};

use crate::compiler::{Chunk, ContractInfo, Failing, Op, RoundStop};
use crate::decimal::{minor_digits, Decimal, MathError, Rounding};
use crate::diagnostic::{Diagnostic, Span};
use crate::parser::{Comparison, TextTool};
use crate::value::Value;

/// One running function, or the main program when `function` is absent.
struct Frame {
    function: Option<usize>,
    slots: Vec<Option<Value>>,
    next: usize,
}

/// Runs `chunk`, writing everything `say` prints to `out`.
pub fn run(chunk: &Chunk, out: &mut impl Write) -> Result<(), Diagnostic> {
    run_with_stats(chunk, out, &mut RunStats::default())
}

/// Runs `chunk` and stops after `steps` instructions.
///
/// `quill run` does not use this. The playground does, so a loop that never ends
/// cannot freeze the page. The program may finish in fewer steps.
pub fn run_with_budget(chunk: &Chunk, out: &mut impl Write, steps: u64) -> Result<(), Diagnostic> {
    let frames = vec![Frame {
        function: None,
        slots: vec![None; chunk.slot_count],
        next: 0,
    }];
    execute(
        chunk,
        out,
        &mut RunStats::default(),
        frames,
        &mut Some(steps),
        None,
        None,
    )
    .map(|_| ())
}

/// A call tried before the program runs, to see whether it breaks a contract.
#[derive(Default)]
struct Trial {
    /// Set when the run stopped at a broken contract, and not for another reason.
    broken: bool,
}

/// `split AMOUNT into COUNT` makes `COUNT` values in one step, so a trial stops at more.
const TRIAL_PARTS: i128 = 1_000;

/// Runs `chunk`, one call and its written arguments, without any effect. Gives back the
/// contract it breaks, if any, and how much of `work` it used.
pub fn try_call(chunk: &Chunk, work: u64) -> (Option<Diagnostic>, u64) {
    let frames = vec![Frame {
        function: None,
        slots: vec![None; chunk.slot_count],
        next: 0,
    }];
    let mut trial = Trial::default();
    let mut left = Some(work);
    let result = execute(
        chunk,
        &mut std::io::sink(),
        &mut RunStats::default(),
        frames,
        &mut left,
        None,
        Some(&mut trial),
    );
    let broken = result.err().filter(|_| trial.broken);
    (broken, work - left.unwrap_or(0))
}

/// Whether a trial has to stop before `op`: it prints, asks, waits, touches a file or a
/// database, or gives a different answer another time. A new instruction has to be
/// placed here, so it can't slip into a trial by accident.
fn outside_a_trial(op: Op, stack: &[Value]) -> bool {
    match op {
        Op::Say
        | Op::Check { .. }
        | Op::CheckFails(_)
        | Op::Native(_)
        | Op::Ask(_)
        | Op::Random
        | Op::PickFrom
        | Op::Seed
        | Op::Begin
        | Op::Commit
        | Op::Rollback => true,
        Op::Clock { part, .. } => {
            matches!(part, crate::clock::Part::Today | crate::clock::Part::Now)
        }
        Op::Split { by_shares: false } => match stack.last() {
            Some(Value::Number(count)) => *count > Decimal::from_int(TRIAL_PARTS),
            _ => true,
        },
        Op::Split { by_shares: true }
        | Op::Constant(_)
        | Op::Store(_)
        | Op::Load(_)
        | Op::Add
        | Op::Subtract
        | Op::Multiply
        | Op::Divide
        | Op::Remainder
        | Op::Negate
        | Op::Not
        | Op::Compare(_)
        | Op::Join(_)
        | Op::JumpIfFalse(_)
        | Op::Jump(_)
        | Op::List(_)
        | Op::Record(_)
        | Op::Length
        | Op::First
        | Op::Append(_)
        | Op::Round { .. }
        | Op::Convert(_)
        | Op::Read(_)
        | Op::GetAt
        | Op::SetAt
        | Op::GetField(_)
        | Op::LengthOf(_)
        | Op::ItemOf(_)
        | Op::FieldOf { .. }
        | Op::Pluck(_)
        | Op::Pick(_)
        | Op::SumField { .. }
        | Op::Group { .. }
        | Op::Gather { .. }
        | Op::AverageField { .. }
        | Op::Text(_)
        | Op::Hash
        | Op::SortBy { .. }
        | Op::Bearer
        | Op::SetField(_)
        | Op::Dup
        | Op::Swap
        | Op::Call(_)
        | Op::Return(_)
        | Op::WrapFound
        | Op::MakeMissing
        | Op::MatchFound(_)
        | Op::Fail
        | Op::OnFail(..)
        | Op::IsWhole
        | Op::Contract(_) => false,
    }
}

/// How big a value is, counted no further than `limit`. A trial pays for the size of
/// what it makes, so text or a list that keeps doubling ends it early.
fn size_of(value: &Value, limit: u64) -> u64 {
    let mut size = 1;
    let mut add = |inner: &Value| {
        if size < limit {
            size += size_of(inner, limit - size);
        }
    };
    match value {
        Value::Text(text) => size += text.len() as u64,
        Value::List(items) => items.iter().for_each(&mut add),
        Value::Record(fields) => fields.iter().for_each(|(_, value)| add(value)),
        Value::Found(inner) => add(inner),
        _ => {}
    }
    size.min(limit)
}

/// Counts successful assertions, including those before a runtime failure.
#[derive(Default)]
pub struct RunStats {
    pub checks_passed: usize,
}

/// Runs a program and adds each successful assertion to `stats`.
pub fn run_with_stats(
    chunk: &Chunk,
    out: &mut impl Write,
    stats: &mut RunStats,
) -> Result<(), Diagnostic> {
    let frames = vec![Frame {
        function: None,
        slots: vec![None; chunk.slot_count],
        next: 0,
    }];
    execute(chunk, out, stats, frames, &mut None, None, None).map(|_| ())
}

/// Calls function `index` of `chunk` with `args`, as a route is called for a request,
/// and gives back what it gives back.
///
/// With a `limit`, the call stops with a problem once it has worked that long. Time
/// spent waiting for `ask` or one of Quill's own functions (a file, another service,
/// the database) doesn't count, so the limit catches a loop that doesn't end, not a
/// slow answer from elsewhere.
pub fn call_function(
    chunk: &Chunk,
    index: usize,
    args: Vec<Value>,
    out: &mut impl Write,
    limit: Option<Duration>,
) -> Result<Option<Value>, Diagnostic> {
    let function = chunk
        .functions
        .get(index)
        .ok_or_else(|| internal(Span::default(), "a call to a function that wasn't compiled"))?;
    let mut slots = vec![None; function.slot_count];
    for (slot, arg) in args.into_iter().enumerate().take(function.arity) {
        slots[slot] = Some(arg);
    }
    let frames = vec![Frame {
        function: Some(index),
        slots,
        next: 0,
    }];
    let deadline = limit.map(|limit| Deadline {
        started: Instant::now(),
        waited: Duration::ZERO,
        limit,
    });
    let mut stack = execute(
        chunk,
        out,
        &mut RunStats::default(),
        frames,
        &mut None,
        deadline,
        None,
    )?;
    Ok(stack.pop())
}

/// How long a call may work, and how long it has spent waiting on things outside it.
struct Deadline {
    started: Instant,
    waited: Duration,
    limit: Duration,
}

impl Deadline {
    fn passed(&self) -> bool {
        self.started.elapsed().saturating_sub(self.waited) > self.limit
    }
}

/// The deadline is looked at once every this many steps, so it costs almost nothing.
const STEPS_BETWEEN_CLOCK_CHECKS: u32 = 1024;

fn too_long(span: Span, limit: Duration) -> Diagnostic {
    let seconds = limit.as_secs().max(1);
    let unit = if seconds == 1 { "second" } else { "seconds" };
    Diagnostic::new(
        span,
        format!(
            "This route worked for more than {seconds} {unit} and hadn't finished, so Quill stopped it.\n\
             A loop may not be ending. Give the loop an end, or allow longer, like QUILL_ROUTE_SECONDS={}.",
            seconds * 2
        ),
    )
}

/// How many calls may be inside each other. A function that calls itself without an end
/// would otherwise take all of the computer's memory.
const MOST_CALLS: usize = 10_000;

fn too_many_calls(span: Span, name: &str) -> Diagnostic {
    Diagnostic::new(
        span,
        format!(
            "{name} was called while {MOST_CALLS} calls were still waiting for their answers, so Quill stopped it.\n\
             A function that calls itself needs a case that gives back a value without calling itself again. \
             To repeat something many times, use for."
        ),
    )
}

/// Runs `frames` until the first of them gives back, and gives back what is left on
/// the stack.
fn execute(
    chunk: &Chunk,
    out: &mut impl Write,
    stats: &mut RunStats,
    mut frames: Vec<Frame>,
    step_budget: &mut Option<u64>,
    mut deadline: Option<Deadline>,
    mut trial: Option<&mut Trial>,
) -> Result<Vec<Value>, Diagnostic> {
    let mut stack: Vec<Value> = Vec::new();
    let mut chance = crate::chance::Chance::default();
    let mut ticks: u32 = 0;
    let permits = crate::native::Permits {
        list: chunk.permits.clone(),
        folder: std::path::PathBuf::from(&chunk.folder),
    };
    // The open connection of a `transaction` block, from Begin until Commit or Rollback.
    let mut transaction: Option<crate::database::Transaction> = None;
    // The stack's height when the transaction began. A rollback trims back to it, so
    // a database call that failed half-way through a line leaves nothing behind.
    let mut transaction_depth = 0;

    loop {
        if frames.is_empty() {
            break;
        }
        let index = frames.len() - 1;
        let function = frames[index].function;
        let at = frames[index].next;
        let (code, spans, returns) = match function {
            None => (&chunk.code, &chunk.spans, false),
            Some(fn_index) => {
                let function = chunk.functions.get(fn_index).ok_or_else(|| {
                    internal(
                        Span {
                            file: 0,
                            line: 1,
                            column: 1,
                            length: 0,
                        },
                        "a call to a function that wasn't compiled",
                    )
                })?;
                (&function.code, &function.spans, function.returns)
            }
        };
        let Some(&op) = code.get(at) else {
            if returns {
                let name = function
                    .and_then(|fn_index| chunk.functions.get(fn_index))
                    .map(|function| function.name.as_str())
                    .unwrap_or("This function");
                return Err(Diagnostic::new(
                    Span {
                        file: 0,
                        line: 1,
                        column: 1,
                        length: 0,
                    },
                    format!(
                        "{name} ended without giving a value back.\n\
                         Add return, and make sure every path reaches it."
                    ),
                ));
            }
            frames.pop();
            continue;
        };
        let span = spans.get(at).copied().unwrap_or(Span {
            file: 0,
            line: 1,
            column: 1,
            length: 0,
        });
        if let Some(left) = step_budget.as_mut() {
            if *left == 0 {
                return Err(Diagnostic::new(
                    span,
                    "This program ran for too many steps and hadn't finished.\n\
                     A loop may not be ending. Give the loop an end, then run it again.",
                ));
            }
            *left -= 1;
        }
        if let Some(clock) = deadline.as_ref() {
            ticks = ticks.wrapping_add(1);
            if ticks.is_multiple_of(STEPS_BETWEEN_CLOCK_CHECKS) && clock.passed() {
                return Err(too_long(span, clock.limit));
            }
        }
        if trial.is_some() && outside_a_trial(op, &stack) {
            return Err(internal(span, "a trial reached something outside its call"));
        }
        let mut next = at + 1;
        match op {
            Op::Constant(i) => {
                let value = chunk
                    .constants
                    .get(i)
                    .cloned()
                    .ok_or_else(|| internal(span, "a constant is missing"))?;
                stack.push(value);
            }
            Op::Store(slot) => {
                let value = pop(&mut stack, span)?;
                let target = frames[index]
                    .slots
                    .get_mut(slot)
                    .ok_or_else(|| internal(span, "a value slot is missing"))?;
                *target = Some(value);
            }
            Op::Load(slot) => {
                stack.push(stored(&frames[index], slot, span)?.clone());
            }
            Op::Say => {
                let value = pop(&mut stack, span)?;
                if let Err(err) = writeln!(out, "{value}") {
                    let message = if err.kind() == std::io::ErrorKind::QuotaExceeded {
                        err.to_string()
                    } else {
                        format!(
                            "Quill couldn't print this line: {err}.\n\
                             The output was closed before the program finished."
                        )
                    };
                    return Err(Diagnostic::new(span, message));
                }
            }
            Op::Check { op, example } => {
                let right = pop(&mut stack, span)?;
                let left = pop(&mut stack, span)?;
                if let Some(message) = check_failure(op, example, &left, &right) {
                    return Err(Diagnostic::new(span, message));
                }
                stats.checks_passed += 1;
            }
            Op::CheckFails(failing) => {
                let failing = chunk
                    .failing
                    .get(failing)
                    .ok_or_else(|| internal(span, "a check of a failure is missing"))?;
                let failed = matches!(stack.last(), Some(Value::Failure { .. }));
                let answer = if failed || failing.gives {
                    Some(pop(&mut stack, span)?)
                } else {
                    None
                };
                let reason = if failing.reason {
                    Some(pop(&mut stack, span)?)
                } else {
                    None
                };
                if let Some(message) = wrong_failure(failing, answer.as_ref(), reason.as_ref()) {
                    return Err(Diagnostic::new(span, message));
                }
                stats.checks_passed += 1;
            }
            Op::Add | Op::Subtract | Op::Multiply | Op::Divide | Op::Remainder => {
                let right = pop(&mut stack, span)?;
                let left = pop(&mut stack, span)?;
                stack.push(calculate(op, left, right, span)?);
            }
            Op::Negate => {
                let value = pop(&mut stack, span)?;
                let negated = match value {
                    Value::Number(number) => Value::Number(
                        number
                            .checked_neg()
                            .map_err(|err| math_error(err, op, span))?,
                    ),
                    Value::Money { amount, currency } => Value::Money {
                        amount: amount
                            .checked_neg()
                            .map_err(|err| math_error(err, op, span))?,
                        currency,
                    },
                    _ => {
                        return Err(internal(
                            span,
                            "a negative value that isn't a number or money",
                        ))
                    }
                };
                stack.push(negated);
            }
            Op::Not => {
                let value = pop_bool(&mut stack, span)?;
                stack.push(Value::Bool(!value));
            }
            Op::Compare(comparison) => {
                let right = pop(&mut stack, span)?;
                let left = pop(&mut stack, span)?;
                let result = compare(comparison, &left, &right)
                    .ok_or_else(|| internal(span, "two values of different kinds were compared"))?;
                stack.push(Value::Bool(result));
            }
            Op::Join(count) => {
                let start = stack
                    .len()
                    .checked_sub(count)
                    .ok_or_else(|| internal(span, "the value stack is empty"))?;
                let text: String = stack.split_off(start).iter().map(Value::in_text).collect();
                stack.push(Value::Text(text));
            }
            Op::JumpIfFalse(target) => {
                if !pop_bool(&mut stack, span)? {
                    next = target;
                }
            }
            Op::Jump(target) => next = target,
            Op::List(count) => {
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(pop(&mut stack, span)?);
                }
                items.reverse();
                stack.push(Value::List(items));
            }
            Op::Record(index) => {
                let names = chunk
                    .records
                    .get(index)
                    .cloned()
                    .ok_or_else(|| internal(span, "a record's fields are missing"))?;
                let mut values = Vec::with_capacity(names.len());
                for _ in &names {
                    values.push(pop(&mut stack, span)?);
                }
                values.reverse();
                stack.push(Value::Record(names.into_iter().zip(values).collect()));
            }
            Op::Length => {
                let value = pop(&mut stack, span)?;
                let Value::List(items) = value else {
                    return Err(internal(span, "the length of something that isn't a list"));
                };
                stack.push(Value::Number(Decimal::from_int(items.len() as i128)));
            }
            Op::First => {
                let Value::List(items) = pop(&mut stack, span)? else {
                    return Err(internal(span, "the first of something that isn't a list"));
                };
                stack.push(match items.into_iter().next() {
                    Some(item) => Value::Found(Box::new(item)),
                    None => Value::Missing,
                });
            }
            Op::Round { rule, to } => {
                let places = match to {
                    RoundStop::Places => Some(pop_number(&mut stack, span)?),
                    _ => None,
                };
                let value = pop(&mut stack, span)?;
                stack.push(round_value(value, rule, to, places, span)?);
            }
            Op::Split { by_shares } => {
                let parts = pop(&mut stack, span)?;
                let amount = pop(&mut stack, span)?;
                match &amount {
                    Value::Text(text) => stack.push(split_text(text, parts, span)?),
                    _ => stack.push(split_money(amount, parts, by_shares, span)?),
                }
            }
            Op::Convert(index) => {
                let currency = field_name(chunk, index, span)?;
                let rate = pop_number(&mut stack, span)?;
                let Value::Money { amount, .. } = pop(&mut stack, span)? else {
                    return Err(internal(span, "convert got something that isn't money"));
                };
                if rate <= Decimal::ZERO {
                    return Err(Diagnostic::new(
                        span,
                        format!(
                            "A rate is more than zero, but this one is {rate}.\n\
                             The rate is how many {currency} one unit of the old currency is worth."
                        ),
                    ));
                }
                let amount = amount
                    .checked_mul(rate)
                    .map_err(|err| math_error(err, Op::Multiply, span))?;
                stack.push(Value::Money { amount, currency });
            }
            Op::Read(index) => {
                let shape = chunk
                    .shapes
                    .get(index)
                    .ok_or_else(|| internal(span, "a reading as a kind that wasn't compiled"))?;
                match pop(&mut stack, span)? {
                    Value::Text(text) => match crate::json::read(&text, shape) {
                        Ok(value) => stack.push(value),
                        Err(reason) => stack.push(Value::failure("Invalid", reason)),
                    },
                    // `query(...) as list of Booking` when the query failed: the failure
                    // goes on to the `on` or `try` of the whole line.
                    failure @ Value::Failure { .. } => stack.push(failure),
                    _ => return Err(internal(span, "as read something that isn't text")),
                }
            }
            Op::Ask(index) => {
                let shape = chunk
                    .asks
                    .get(index)
                    .ok_or_else(|| internal(span, "a question that wasn't compiled"))?;
                let Value::Text(question) = pop(&mut stack, span)? else {
                    return Err(internal(span, "ask got a question that isn't text"));
                };
                let asked = deadline.as_ref().map(|_| Instant::now());
                let answer = crate::ai::ask(&question, shape.as_ref(), &permits)
                    .map_err(|message| Diagnostic::new(span, message))?;
                if let (Some(clock), Some(asked)) = (deadline.as_mut(), asked) {
                    clock.waited += asked.elapsed();
                }
                stack.push(answer);
            }
            Op::Native(index) => {
                let arity = crate::native::NATIVES
                    .get(index)
                    .map(|native| native.params.len())
                    .ok_or_else(|| {
                        internal(span, "a call to a native function that doesn't exist")
                    })?;
                let mut args = Vec::with_capacity(arity);
                for _ in 0..arity {
                    args.push(pop(&mut stack, span)?);
                }
                args.reverse();
                let called = deadline.as_ref().map(|_| Instant::now());
                let outcome = crate::native::call(index, args, &permits, &mut transaction);
                if let (Some(clock), Some(called)) = (deadline.as_mut(), called) {
                    clock.waited += called.elapsed();
                }
                match outcome {
                    Ok(crate::native::Outcome::Value(value)) => stack.push(value),
                    Ok(crate::native::Outcome::Nothing) => {}
                    Err(message) => return Err(Diagnostic::new(span, message)),
                }
            }
            Op::Append(slot) => {
                let item = pop(&mut stack, span)?;
                let list = frames[index].slots.get_mut(slot).and_then(Option::as_mut);
                let Some(Value::List(items)) = list else {
                    return Err(internal(
                        span,
                        "an item added to something that isn't a list",
                    ));
                };
                items.push(item);
            }
            Op::GetAt => {
                let index = pop_number(&mut stack, span)?;
                let list = pop(&mut stack, span)?;
                let position = list_position(&list, index, span)?;
                let Value::List(items) = list else {
                    return Err(internal(span, "an item from something that isn't a list"));
                };
                stack.push(items[position].clone());
            }
            Op::LengthOf(slot) => {
                let Value::List(items) = stored(&frames[index], slot, span)? else {
                    return Err(internal(span, "the length of something that isn't a list"));
                };
                let length = Decimal::from_int(items.len() as i128);
                stack.push(Value::Number(length));
            }
            Op::ItemOf(slot) => {
                let wanted = pop_number(&mut stack, span)?;
                let list = stored(&frames[index], slot, span)?;
                let position = list_position(list, wanted, span)?;
                let Value::List(items) = list else {
                    return Err(internal(span, "an item from something that isn't a list"));
                };
                stack.push(items[position].clone());
            }
            Op::FieldOf { slot, name } => {
                let name = field_name(chunk, name, span)?;
                let record = stored(&frames[index], slot, span)?;
                stack.push(record_field(record, &name, span)?);
            }
            Op::SetAt => {
                let new_item = pop(&mut stack, span)?;
                let index = pop_number(&mut stack, span)?;
                let list = pop(&mut stack, span)?;
                let position = list_position(&list, index, span)?;
                let Value::List(mut items) = list else {
                    return Err(internal(span, "a change to something that isn't a list"));
                };
                items[position] = new_item;
                stack.push(Value::List(items));
            }
            Op::GetField(index) => {
                let name = field_name(chunk, index, span)?;
                let record = pop(&mut stack, span)?;
                stack.push(record_field(&record, &name, span)?);
            }
            Op::SetField(index) => {
                let name = field_name(chunk, index, span)?;
                let new_value = pop(&mut stack, span)?;
                let record = pop(&mut stack, span)?;
                let Value::Record(mut fields) = record else {
                    return Err(internal(span, "a change to something that isn't a record"));
                };
                let Some(field) = fields.iter_mut().find(|(field, _)| field == &name) else {
                    return Err(Diagnostic::new(
                        span,
                        format!(
                            "This record has no field called {name}.\n\
                             Its fields are {}.",
                            fields
                                .iter()
                                .map(|(field, _)| field.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                };
                field.1 = new_value;
                stack.push(Value::Record(fields));
            }
            Op::Pluck(index) => {
                let name = field_name(chunk, index, span)?;
                let list = pop(&mut stack, span)?;
                stack.push(pluck(list, &name, span)?);
            }
            Op::Pick(index) => {
                let names = chunk
                    .picks
                    .get(index)
                    .cloned()
                    .ok_or_else(|| internal(span, "the fields of a get were not compiled"))?;
                let list = pop(&mut stack, span)?;
                stack.push(pick(list, &names, span)?);
            }
            Op::SumField { name, currency } => {
                let code = match currency {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let field = match name {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let list = pop(&mut stack, span)?;
                stack.push(sum_field(list, field.as_deref(), code.as_deref(), span)?);
            }
            Op::Group {
                by,
                amount,
                currency,
                average,
            } => {
                let average = match average {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let by = field_name(chunk, by, span)?;
                let amount = match amount {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let code = match currency {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let list = pop(&mut stack, span)?;
                let measure = match (amount.as_deref(), average.as_deref()) {
                    (Some(field), Some(written)) => Measure::Average { field, written },
                    (Some(field), None) => Measure::Sum {
                        field,
                        currency: code.as_deref(),
                    },
                    (None, _) => Measure::Count,
                };
                stack.push(group(list, &by, measure, span)?);
            }
            Op::Gather { outer, inner } => {
                let nested = field_name(chunk, inner, span)?;
                let field = field_name(chunk, outer, span)?;
                let source = pop(&mut stack, span)?;
                stack.push(gather(source, &field, &nested, span)?);
            }
            Op::AverageField { name, list } => {
                let field = match name {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let written = field_name(chunk, list, span)?;
                let source = pop(&mut stack, span)?;
                stack.push(average_field(source, field.as_deref(), &written, span)?);
            }
            Op::Text(tool) => {
                let mut args = Vec::with_capacity(tool.arg_count());
                for _ in 0..tool.arg_count() {
                    args.push(pop(&mut stack, span)?);
                }
                args.reverse();
                let value = pop(&mut stack, span)?;
                stack.push(text_tool(tool, value, args, span)?);
            }
            Op::Clock { part, count } => {
                let mut args = Vec::with_capacity(count);
                for _ in 0..count {
                    args.push(pop(&mut stack, span)?);
                }
                args.reverse();
                let value = crate::clock::run(part, args)
                    .map_err(|message| Diagnostic::new(span, message))?;
                stack.push(value);
            }
            Op::Random => {
                let high = pop_number(&mut stack, span)?;
                let low = pop_number(&mut stack, span)?;
                stack.push(chance.random(&low, &high, span)?);
            }
            Op::PickFrom => {
                let list = pop(&mut stack, span)?;
                stack.push(chance.pick_from(list, span)?);
            }
            Op::Bearer => {
                let request = pop(&mut stack, span)?;
                stack.push(
                    crate::sessions::bearer_of(&request)
                        .map_err(|message| Diagnostic::new(span, message))?,
                );
            }
            Op::Hash => {
                let text = match pop(&mut stack, span)? {
                    Value::Text(text) => text,
                    other => {
                        return Err(Diagnostic::new(
                            span,
                            format!(
                                "hash needs text, but got {}.\n\
                                 hash secret turns that text into 64 hex letters.",
                                other.written()
                            ),
                        ));
                    }
                };
                stack.push(Value::Text(crate::chance::hash_text(&text)));
            }
            Op::Seed => {
                let number = pop_number(&mut stack, span)?;
                let Some(n) = number.whole() else {
                    return Err(Diagnostic::new(
                        span,
                        format!(
                            "seed needs a whole number, but got {number}.\n\
                             seed 42 makes random and pick give the same answers each run."
                        ),
                    ));
                };
                chance.seed(n);
            }
            Op::SortBy { name, highest } => {
                let field = match name {
                    Some(index) => Some(field_name(chunk, index, span)?),
                    None => None,
                };
                let list = pop(&mut stack, span)?;
                stack.push(sort_by(list, field.as_deref(), highest, span)?);
            }
            Op::Dup => {
                let value = stack
                    .last()
                    .cloned()
                    .ok_or_else(|| internal(span, "the value stack is empty"))?;
                stack.push(value);
            }
            Op::Swap => {
                let top = pop(&mut stack, span)?;
                let under = pop(&mut stack, span)?;
                stack.push(top);
                stack.push(under);
            }
            Op::Call(fn_index) => {
                let function = chunk
                    .functions
                    .get(fn_index)
                    .ok_or_else(|| internal(span, "a call to a function that wasn't compiled"))?;
                if frames.len() > MOST_CALLS {
                    return Err(too_many_calls(span, &function.name));
                }
                let mut slots = vec![None; function.slot_count];
                for slot in (0..function.arity).rev() {
                    slots[slot] = Some(pop(&mut stack, span)?);
                }
                frames[index].next = next;
                frames.push(Frame {
                    function: Some(fn_index),
                    slots,
                    next: 0,
                });
                continue;
            }
            Op::Return(gives) => {
                let value = if gives {
                    Some(pop(&mut stack, span)?)
                } else {
                    None
                };
                frames.pop();
                if let Some(value) = value {
                    stack.push(value);
                }
                continue;
            }
            Op::WrapFound => {
                let value = pop(&mut stack, span)?;
                stack.push(Value::Found(Box::new(value)));
            }
            Op::MakeMissing => stack.push(Value::Missing),
            Op::MatchFound(target) => {
                let value = pop(&mut stack, span)?;
                match value {
                    Value::Missing => next = target,
                    Value::Found(inner) => stack.push(*inner),
                    _ => return Err(internal(span, "when opened a value that isn't a maybe")),
                }
            }
            Op::Begin => {
                let Value::Text(target) = pop(&mut stack, span)? else {
                    return Err(internal(span, "a transaction begun without a database"));
                };
                if transaction.is_some() {
                    return Err(internal(span, "a transaction begun inside another"));
                }
                transaction_depth = stack.len();
                match crate::native::begin_transaction(&target, &permits) {
                    Ok(open) => transaction = Some(open),
                    Err(crate::database::Trouble::Failed(reason)) => {
                        stack.push(Value::failure(crate::database::FAILED, reason));
                    }
                    Err(crate::database::Trouble::Mistake(message)) => {
                        return Err(Diagnostic::new(span, message));
                    }
                }
            }
            Op::Commit => {
                let Some(open) = transaction.take() else {
                    return Err(internal(span, "a transaction committed without one open"));
                };
                match crate::database::commit(open) {
                    Ok(()) => {}
                    Err(crate::database::Trouble::Failed(reason)) => {
                        stack.push(Value::failure(crate::database::FAILED, reason));
                    }
                    Err(crate::database::Trouble::Mistake(message)) => {
                        return Err(Diagnostic::new(span, message));
                    }
                }
            }
            Op::Rollback => {
                if let Some(open) = transaction.take() {
                    crate::database::rollback(open);
                }
                // The failure's reason is on top; values a line had begun to work out
                // are below it.
                let reason = pop(&mut stack, span)?;
                stack.truncate(transaction_depth);
                stack.push(reason);
            }
            Op::Fail => {
                let Value::Text(name) = pop(&mut stack, span)? else {
                    return Err(internal(span, "a failure without a name"));
                };
                let Value::Text(reason) = pop(&mut stack, span)? else {
                    return Err(internal(span, "a failure without a reason"));
                };
                frames.pop();
                if frames.is_empty() {
                    let why = if reason == name {
                        String::new()
                    } else {
                        format!(" ({reason})")
                    };
                    return Err(Diagnostic::new(
                        span,
                        format!(
                            "{name} wasn't handled{why}.\n\
                             Add on {name} under the call, or fails {name} on the function that tries it."
                        ),
                    ));
                }
                stack.push(Value::Failure { name, reason });
                continue;
            }
            Op::OnFail(constant, target) => {
                let name = match chunk.constants.get(constant) {
                    Some(Value::Text(name)) => name.clone(),
                    _ => return Err(internal(span, "a failure handler is missing its name")),
                };
                if matches!(stack.last(), Some(Value::Failure { name: failure, .. }) if failure == &name)
                {
                    if let Some(Value::Failure { reason, .. }) = stack.pop() {
                        stack.push(Value::Text(reason));
                    }
                    next = target;
                }
            }
            Op::IsWhole => {
                let value = pop(&mut stack, span)?;
                stack.push(Value::Bool(is_whole(&value)));
            }
            Op::Contract(contract) => {
                if !pop_bool(&mut stack, span)? {
                    let contract = chunk
                        .contracts
                        .get(contract)
                        .ok_or_else(|| internal(span, "a contract is missing"))?;
                    if let Some(trial) = trial.as_deref_mut() {
                        trial.broken = true;
                    }
                    return Err(Diagnostic::new(
                        span,
                        broken_contract(contract, &frames[index].slots, call_line(chunk, &frames)),
                    ));
                }
            }
        }
        if let (Some(_), Some(left), Some(top)) = (&trial, step_budget.as_mut(), stack.last()) {
            *left -= size_of(top, *left);
        }
        if let Some(frame) = frames.get_mut(index) {
            frame.next = next;
        }
    }
    Ok(stack)
}

/// `round x`, `round x to cents` or `round x to 2 places`.
fn round_value(
    value: Value,
    rule: Rounding,
    to: RoundStop,
    places: Option<Decimal>,
    span: Span,
) -> Result<Value, Diagnostic> {
    let places = match places {
        Some(count) => match count.whole() {
            Some(count @ 0..=20) => count as u32,
            _ => {
                return Err(Diagnostic::new(
                    span,
                    format!(
                        "round keeps a whole number of places, from 0 to 20, \
                         but this asks for {count}.\n\
                         round x to 2 places keeps 2 digits after the point."
                    ),
                ))
            }
        },
        None => 0,
    };
    let too_large = |err| math_error(err, Op::Multiply, span);
    match value {
        Value::Number(number) => Ok(Value::Number(
            number.round_to(places, rule).map_err(too_large)?,
        )),
        Value::Money { amount, currency } => {
            let places = match to {
                RoundStop::Cents => minor_digits(&currency),
                _ => places,
            };
            let amount = amount.round_to(places, rule).map_err(too_large)?;
            Ok(Value::Money { amount, currency })
        }
        _ => Err(internal(span, "round got something that isn't a number")),
    }
}

/// The most parts `split ... into` makes.
const MOST_PARTS: usize = 1_000_000;

/// `split 100 USD into 3` or `split fee by list 70, 30`. Each part is whole cents, and
/// the parts add up to the amount: a cent left over goes to the first parts.
fn split_money(
    amount: Value,
    parts: Value,
    by_shares: bool,
    span: Span,
) -> Result<Value, Diagnostic> {
    let Value::Money { amount, currency } = amount else {
        return Err(internal(span, "split got something that isn't money"));
    };
    let places = minor_digits(&currency);
    let unit = if places == 0 {
        "whole units"
    } else {
        "whole cents"
    };
    let Some(total) = amount.count_of(places) else {
        return Err(Diagnostic::new(
            span,
            format!(
                "split shares out {unit}, but {} has a part smaller than that.\n\
                 Round it first: round it to cents, then split it.",
                Value::Money {
                    amount,
                    currency: currency.clone()
                }
            ),
        ));
    };
    let too_large = || math_error(MathError::TooLarge, Op::Multiply, span);
    let mut counts: Vec<i128> = Vec::new();
    if by_shares {
        let Value::List(items) = &parts else {
            return Err(internal(span, "split by got something that isn't a list"));
        };
        let mut shares = Vec::new();
        for item in items {
            let Value::Number(share) = item else {
                return Err(internal(span, "a share isn't a number"));
            };
            shares.push(*share);
        }
        let negative = shares.iter().any(|share| *share < Decimal::ZERO);
        let all_zero = shares.iter().all(|share| share.is_zero());
        if shares.is_empty() || negative || all_zero {
            return Err(Diagnostic::new(
                span,
                format!(
                    "split by needs shares of zero or more, with at least one above zero, \
                     but the shares are {}.\n\
                     split 1000 USD by list 70, 30 gives 700 USD and 300 USD.",
                    parts.written()
                ),
            ));
        }
        // Count every share in the same small unit, so the sums stay whole numbers.
        let units: Vec<i128> = (0..=38)
            .find_map(|places| shares.iter().map(|share| share.count_of(places)).collect())
            .ok_or_else(too_large)?;
        let whole: i128 = units
            .iter()
            .try_fold(0i128, |sum, units| sum.checked_add(*units))
            .ok_or_else(too_large)?;
        for share in &units {
            let part = total
                .checked_mul(*share)
                .ok_or_else(too_large)?
                .div_euclid(whole);
            counts.push(part);
        }
    } else {
        let Value::Number(count) = parts else {
            return Err(internal(
                span,
                "split into got something that isn't a number",
            ));
        };
        let count = match count.whole() {
            Some(count) if count >= 1 => count,
            _ => {
                return Err(Diagnostic::new(
                    span,
                    format!(
                        "split makes a whole number of parts, at least 1, \
                         but this asks for {count}."
                    ),
                ))
            }
        };
        let size = match usize::try_from(count) {
            Ok(size) if size <= MOST_PARTS => size,
            _ => {
                return Err(Diagnostic::new(
                    span,
                    format!(
                        "split makes at most 1,000,000 parts, but this asks for {count}.\n\
                         Every part is kept in memory, so more could stop the program.\n\
                         If the number comes from outside, check it before the split."
                    ),
                ))
            }
        };
        counts = vec![total.div_euclid(count); size];
    }
    let mut left = counts
        .iter()
        .try_fold(total, |left, part| left.checked_sub(*part))
        .ok_or_else(too_large)?;
    for part in counts.iter_mut() {
        if left <= 0 {
            break;
        }
        *part += 1;
        left -= 1;
    }
    Ok(Value::List(
        counts
            .into_iter()
            .map(|part| Value::Money {
                amount: Decimal::from_count(part, places),
                currency: currency.clone(),
            })
            .collect(),
    ))
}

fn calculate(op: Op, left: Value, right: Value, span: Span) -> Result<Value, Diagnostic> {
    let numbers = |left: Decimal, right: Decimal| match op {
        Op::Add => left.checked_add(right),
        Op::Subtract => left.checked_sub(right),
        Op::Multiply => left.checked_mul(right),
        Op::Divide => left.checked_div(right),
        _ => left.checked_rem(right),
    };
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => Ok(Value::Number(
            numbers(left, right).map_err(|err| math_error(err, op, span))?,
        )),
        (
            Value::Money {
                amount: left,
                currency,
            },
            Value::Money {
                amount: right,
                currency: right_code,
            },
        ) if currency == right_code && matches!(op, Op::Add | Op::Subtract) => Ok(Value::Money {
            amount: numbers(left, right).map_err(|err| math_error(err, op, span))?,
            currency,
        }),
        (Value::Money { amount, currency }, Value::Number(right))
            if matches!(op, Op::Multiply | Op::Divide) =>
        {
            Ok(Value::Money {
                amount: numbers(amount, right).map_err(|err| math_error(err, op, span))?,
                currency,
            })
        }
        (Value::Number(left), Value::Money { amount, currency }) if matches!(op, Op::Multiply) => {
            Ok(Value::Money {
                amount: numbers(left, amount).map_err(|err| math_error(err, op, span))?,
                currency,
            })
        }
        // `orders + list item`: the items of both lists, in order.
        (Value::List(mut left), Value::List(right)) if op == Op::Add => {
            left.extend(right);
            Ok(Value::List(left))
        }
        // `booking.starts + 2 hours`, `today - 1 week`, `3 days + today`.
        (moment @ (Value::Date(_) | Value::Time(_)), Value::Duration { count, unit })
            if matches!(op, Op::Add | Op::Subtract) =>
        {
            shift(&moment, count, unit, op == Op::Subtract, span)
        }
        (Value::Duration { count, unit }, moment @ (Value::Date(_) | Value::Time(_)))
            if op == Op::Add =>
        {
            shift(&moment, count, unit, false, span)
        }
        _ => Err(internal(
            span,
            "a calculation on values that can't be combined",
        )),
    }
}

/// `moment` moved by a duration. A date moves by days, weeks, months or years.
fn shift(
    moment: &Value,
    count: i64,
    unit: crate::clock::Unit,
    back: bool,
    span: Span,
) -> Result<Value, Diagnostic> {
    if matches!(moment, Value::Date(_)) && !unit.moves_a_date() {
        return Err(Diagnostic::new(
            span,
            format!(
                "A date has no time of day, so it can't move by {count} {}.\n\
                 Move a date by days, weeks, months or years, or use a time, \
                 like now + 2 hours.",
                unit.word(count)
            ),
        ));
    }
    crate::clock::shift(moment, count, unit, back).map_err(|message| Diagnostic::new(span, message))
}

/// Whether `left op right` is true. `None` if the values can't be compared.
fn compare(op: Comparison, left: &Value, right: &Value) -> Option<bool> {
    match op {
        Comparison::Equal | Comparison::NotEqual => {
            let maybes = matches!(
                (left, right),
                (Value::Found(_), Value::Missing) | (Value::Missing, Value::Found(_))
            );
            if !maybes && std::mem::discriminant(left) != std::mem::discriminant(right) {
                return None;
            }
            let equal = left == right;
            Some(if op == Comparison::Equal {
                equal
            } else {
                !equal
            })
        }
        _ => {
            let (left, right) = match (left, right) {
                (Value::Number(left), Value::Number(right)) => (left, right),
                (
                    Value::Money {
                        amount: left,
                        currency: left_code,
                    },
                    Value::Money {
                        amount: right,
                        currency: right_code,
                    },
                ) if left_code == right_code => (left, right),
                _ => {
                    let order = crate::clock::compare(left, right)?;
                    return Some(match op {
                        Comparison::Less => order.is_lt(),
                        Comparison::LessEqual => order.is_le(),
                        Comparison::Greater => order.is_gt(),
                        _ => order.is_ge(),
                    });
                }
            };
            Some(match op {
                Comparison::Less => left < right,
                Comparison::LessEqual => left <= right,
                Comparison::Greater => left > right,
                _ => left >= right,
            })
        }
    }
}

/// `None` when the check passes. Otherwise a message saying why it failed.
fn check_failure(op: Comparison, example: bool, left: &Value, right: &Value) -> Option<String> {
    let (word, a) = if example {
        ("example", "An")
    } else {
        ("check", "A")
    };
    match compare(op, left, right) {
        Some(true) => None,
        Some(false) => {
            let (l, r) = (left.written(), right.written());
            let why = match op {
                Comparison::Equal => format!(
                    "One side is {l} and the other is {r}.\n\
                     {a} {word} passes only when both sides are the same value, so change one of them to match."
                ),
                Comparison::NotEqual => format!(
                    "Both sides are {l}, but this {word} expects them to be different."
                ),
                Comparison::Less => format!("{l} is not less than {r}."),
                Comparison::LessEqual => format!("{l} is more than {r}."),
                Comparison::Greater => format!("{l} is not more than {r}."),
                Comparison::GreaterEqual => format!("{l} is less than {r}."),
            };
            Some(format!("This {word} failed.\n{why}"))
        }
        None => Some(format!(
            "This {word} compares {} ({}) to {} ({}).\n\
             Both sides have to be the same kind of value.\n\
             Quill won't turn one into the other, so make them both text or both numbers.",
            left.kind_name(),
            left.written(),
            right.kind_name(),
            right.written()
        )),
    }
}

/// Why `check CALL fails NAME` doesn't pass. `answer` is what the call left: a failure,
/// its value, or nothing.
fn wrong_failure(
    failing: &Failing,
    answer: Option<&Value>,
    reason: Option<&Value>,
) -> Option<String> {
    let Failing { call, name, .. } = failing;
    let word = if failing.example { "example" } else { "check" };
    let why = match answer {
        Some(Value::Failure {
            name: failed,
            reason: given,
        }) => {
            if failed != name {
                let because = if given == failed {
                    String::new()
                } else {
                    format!(" ({given})")
                };
                format!("{call} has to fail with {name}, but it failed with {failed}{because}.")
            } else {
                match reason {
                    Some(Value::Text(wanted)) if wanted != given => format!(
                        "{call} failed with {name}, but for another reason.\n\
                         Its reason is {}, and this {word} expects {}.",
                        Value::Text(given.clone()).written(),
                        Value::Text(wanted.clone()).written()
                    ),
                    _ => return None,
                }
            }
        }
        Some(value) => format!(
            "{call} has to fail with {name}, but it gave back {}.",
            value.written()
        ),
        None => format!("{call} has to fail with {name}, but it finished without failing."),
    };
    Some(format!("This {word} failed.\n{why}"))
}

/// The line that called the function running now.
fn call_line(chunk: &Chunk, frames: &[Frame]) -> Option<usize> {
    let caller = frames.get(frames.len().checked_sub(2)?)?;
    let spans = match caller.function {
        None => &chunk.spans,
        Some(fn_index) => &chunk.functions.get(fn_index)?.spans,
    };
    spans.get(caller.next.checked_sub(1)?).map(|span| span.line)
}

/// Whether the numbers in a value are whole. A missing value has none.
fn is_whole(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.whole().is_some(),
        Value::Found(inner) => is_whole(inner),
        Value::List(items) => items.iter().all(is_whole),
        _ => true,
    }
}

/// What a broken `require` or `ensure` says: the rule, the values it read, and whose
/// mistake it is.
fn broken_contract(
    contract: &ContractInfo,
    slots: &[Option<Value>],
    call_line: Option<usize>,
) -> String {
    let ContractInfo {
        function,
        ensure,
        condition,
        rule,
        whole,
        names,
        made,
    } = contract;
    let values: Vec<String> = names
        .iter()
        .filter_map(|(name, slot)| {
            let value = slots.get(*slot)?.as_ref()?;
            Some(format!("{name} is {}", value.written()))
        })
        .collect();
    let found = match values.as_slice() {
        [] => "it was false".to_string(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    if let Some((name, kind)) = whole {
        let round = "round gives a whole number, or write number to take any number.";
        if *made {
            return format!("A {function} takes {name} as {kind}, but {found}.\n{round}");
        }
        if *ensure {
            return format!(
                "{function} gives back {kind}, but {found}.\n\
                 The mistake is inside {function}: it was about to give back a value \
                 that isn't whole. {round}"
            );
        }
        let call = match call_line {
            Some(line) => format!("The call on line {line}"),
            None => "The call".to_string(),
        };
        return format!(
            "{function} takes {name} as {kind}, but {found}.\n\
             {call} gave {function} a value that isn't whole. {round}"
        );
    }
    if let (Some((field, range)), true) = (rule, made) {
        return format!(
            "A {function} takes {field} {range}, but {found}.\n\
             A {function} can't be made with a value outside that range. \
             Check the value before making the {function}."
        );
    }
    if let Some((param, range)) = rule {
        let call = match call_line {
            Some(line) => format!("The call on line {line}"),
            None => "The call".to_string(),
        };
        return format!(
            "{function} takes {param} {range}, but {found}.\n\
             {call} gave {function} a value outside that range. \
             Check the value before calling {function}."
        );
    }
    if *ensure {
        format!(
            "{function} ensures {condition}, but {found}.\n\
             The mistake is inside {function}: it was about to give back a value \
             that breaks its own ensure."
        )
    } else {
        let call = match call_line {
            Some(line) => format!("The call on line {line}"),
            None => "The call".to_string(),
        };
        format!(
            "{function} requires {condition}, but {found}.\n\
             {call} gave {function} a value it doesn't accept. \
             Check the value before calling {function}."
        )
    }
}

fn math_error(err: MathError, op: Op, span: Span) -> Diagnostic {
    match err {
        MathError::DivideByZero => {
            let doing = if op == Op::Divide {
                "This divides by zero"
            } else {
                "This takes the remainder of dividing by zero"
            };
            Diagnostic::new(
                span,
                format!(
                    "{doing}, which has no answer.\n\
                     The number on the right was 0 when this line ran. \
                     Use when to handle zero before dividing."
                ),
            )
        }
        MathError::TooLarge => Diagnostic::new(
            span,
            "The result of this calculation is too big for a Quill number.\n\
             Numbers can have up to 38 digits in total, before and after the point.",
        ),
    }
}

/// Where `index` sits in `list`. Position 1 is the first item.
fn list_position(list: &Value, index: Decimal, span: Span) -> Result<usize, Diagnostic> {
    let Value::List(items) = list else {
        return Err(internal(span, "an item from something that isn't a list"));
    };
    let Some(position) = index.whole() else {
        return Err(Diagnostic::new(
            span,
            format!(
                "A list position has to be a whole number, but {index} isn't.\n\
                 Lists count from 1: the first item is at 1."
            ),
        ));
    };
    if position < 1 {
        return Err(Diagnostic::new(
            span,
            format!(
                "Lists count from 1, so {position} isn't a position in this list.\n\
                 The first item is at 1."
            ),
        ));
    }
    let Some(position) = usize::try_from(position).ok() else {
        return Err(Diagnostic::new(
            span,
            "This position is too big for a list.\n\
             Lists count from 1, and this one doesn't go that far."
                .to_string(),
        ));
    };
    if items.is_empty() {
        return Err(Diagnostic::new(
            span,
            "This list is empty, so it has no items to pick.\n\
             Add an item before asking for one.",
        ));
    }
    if position > items.len() {
        let last = items.len();
        return Err(Diagnostic::new(
            span,
            format!(
                "This list has {last} {}, so {position} is past the end.\n\
                 The last item is at {last}.",
                if last == 1 { "item" } else { "items" }
            ),
        ));
    }
    Ok(position - 1)
}

fn field_name(chunk: &Chunk, index: usize, span: Span) -> Result<String, Diagnostic> {
    match chunk.constants.get(index) {
        Some(Value::Text(name)) => Ok(name.clone()),
        _ => Err(internal(span, "a field name is missing")),
    }
}

/// The field of each record. A missing amount is left out. A found amount is unwrapped.
fn pluck(list: Value, field: &str, span: Span) -> Result<Value, Diagnostic> {
    if let Value::Record(_) = list {
        return record_field(&list, field, span);
    }
    let Value::List(items) = list else {
        return Err(internal(span, "a field from something that isn't a list"));
    };
    let mut values = Vec::new();
    for item in items {
        if let Some(value) = present(record_field(&item, field, span)?) {
            values.push(value);
        }
    }
    Ok(Value::List(values))
}

/// A record of the named fields, for each record in the list.
fn pick(list: Value, names: &[String], span: Span) -> Result<Value, Diagnostic> {
    if let Value::Record(_) = list {
        return Ok(Value::Record(picked_fields(&list, names, span)?));
    }
    let Value::List(items) = list else {
        return Err(internal(span, "fields from something that isn't a list"));
    };
    let mut records = Vec::new();
    for item in items {
        records.push(Value::Record(picked_fields(&item, names, span)?));
    }
    Ok(Value::List(records))
}

fn picked_fields(
    record: &Value,
    names: &[String],
    span: Span,
) -> Result<Vec<(String, Value)>, Diagnostic> {
    let mut fields = Vec::new();
    for name in names {
        fields.push((name.clone(), record_field(record, name, span)?));
    }
    Ok(fields)
}

/// Adds `field` of each record, or the items themselves when there is no field. One record
/// gives that one amount. A missing amount is left out.
fn sum_field(
    list: Value,
    field: Option<&str>,
    currency: Option<&str>,
    span: Span,
) -> Result<Value, Diagnostic> {
    let items = match list {
        Value::List(items) => items,
        Value::Record(_) => vec![list],
        _ => return Err(internal(span, "a sum of something that isn't a record")),
    };
    let mut total_number: Option<Decimal> = None;
    let mut total_money: Option<(Decimal, String)> = None;
    for item in items {
        let value = match field {
            Some(field) => record_field(&item, field, span)?,
            None => item,
        };
        let Some(value) = present(value) else {
            continue;
        };
        match value {
            Value::Number(amount) => {
                total_number = Some(match total_number {
                    None => amount,
                    Some(so_far) => add_amounts(so_far, amount, span)?,
                });
            }
            Value::Money { amount, currency } => match total_money {
                None => total_money = Some((amount, currency)),
                Some((so_far, code)) if code == currency => {
                    total_money = Some((add_amounts(so_far, amount, span)?, code));
                }
                Some((_, code)) => {
                    return Err(Diagnostic::new(
                        span,
                        format!(
                            "This sum holds money in {code}, and this record holds money in {currency}.\n\
                             Add amounts in one currency: sum fee of roster."
                        ),
                    ));
                }
            },
            _ => return Err(internal(span, "a sum of something that isn't an amount")),
        }
    }
    if let Some((amount, code)) = total_money {
        return Ok(Value::Money {
            amount,
            currency: code,
        });
    }
    if let Some(amount) = total_number {
        return Ok(Value::Number(amount));
    }
    if let Some(code) = currency {
        return Ok(Value::Money {
            amount: Decimal::ZERO,
            currency: code.to_string(),
        });
    }
    Ok(Value::Number(Decimal::ZERO))
}

/// What each group of `by` gives.
enum Measure<'a> {
    Sum {
        field: &'a str,
        currency: Option<&'a str>,
    },
    Count,
    /// `written` is the list as the program wrote it, for the message when a group has no
    /// amount.
    Average {
        field: &'a str,
        written: &'a str,
    },
}

/// One record for each value of `by`, in the order they first appear, with the group's
/// sum, `count`, or average. A record whose value is missing is left out.
fn group(list: Value, by: &str, measure: Measure, span: Span) -> Result<Value, Diagnostic> {
    let Value::List(items) = list else {
        return Err(internal(span, "a group of something that isn't a list"));
    };
    let mut groups: Vec<(Value, Vec<Value>)> = Vec::new();
    for item in items {
        let Some(key) = present(record_field(&item, by, span)?) else {
            continue;
        };
        match groups.iter_mut().find(|(seen, _)| *seen == key) {
            Some((_, members)) => members.push(item),
            None => groups.push((key, vec![item])),
        }
    }
    let mut rows = Vec::with_capacity(groups.len());
    for (key, members) in groups {
        let (name, value) = match measure {
            Measure::Sum { field, currency } => (
                field,
                sum_field(Value::List(members), Some(field), currency, span)?,
            ),
            Measure::Count => (
                "count",
                Value::Number(Decimal::from_int(members.len() as i128)),
            ),
            Measure::Average { field, written } => {
                let mut any = false;
                for member in &members {
                    any |= present(record_field(member, field, span)?).is_some();
                }
                if !any {
                    return Err(Diagnostic::new(
                        span,
                        format!(
                            "There is nothing to average for {by} {}: every {field} there is missing.\n\
                             An average needs at least one. Keep only the records that have one: \
                             average {field} of {written} where {field} != missing by {by}.",
                            key.written()
                        ),
                    ));
                }
                (
                    field,
                    average_field(Value::List(members), Some(field), written, span)?,
                )
            }
        };
        let name = name.to_string();
        rows.push(Value::Record(vec![(by.to_string(), key), (name, value)]));
    }
    Ok(Value::List(rows))
}

/// The sum of the field, divided by how many records have it. A missing amount is left out.
/// Money is rounded to its smallest unit, half to even, as banks do.
fn average_field(
    source: Value,
    field: Option<&str>,
    written: &str,
    span: Span,
) -> Result<Value, Diagnostic> {
    let items = match source {
        Value::List(items) => items,
        Value::Record(_) => vec![source],
        _ => {
            return Err(internal(
                span,
                "an average of something that isn't a record",
            ))
        }
    };
    let mut total = Decimal::ZERO;
    let mut count: i128 = 0;
    let mut currency: Option<String> = None;
    for item in items {
        let value = match field {
            Some(field) => record_field(&item, field, span)?,
            None => item,
        };
        let Some(value) = present(value) else {
            continue;
        };
        let amount = match value {
            Value::Number(amount) => amount,
            Value::Money {
                amount,
                currency: code,
            } => {
                currency = Some(code);
                amount
            }
            _ => {
                return Err(internal(
                    span,
                    "an average of something that isn't an amount",
                ))
            }
        };
        total = add_amounts(total, amount, span)?;
        count += 1;
    }
    if count == 0 {
        return Err(Diagnostic::new(
            span,
            format!(
                "There is nothing to average: {written} has no {}.\n\
                 An average needs at least one. Check count of {written} first, in a when.",
                field.unwrap_or("amounts")
            ),
        ));
    }
    let average = total
        .checked_div(Decimal::from_int(count))
        .map_err(|err| math_error(err, Op::Divide, span))?;
    match currency {
        Some(code) => {
            let amount = average
                .round_to(
                    crate::decimal::minor_digits(&code),
                    crate::decimal::Rounding::Nearest,
                )
                .map_err(|err| math_error(err, Op::Divide, span))?;
            Ok(Value::Money {
                amount,
                currency: code,
            })
        }
        None => Ok(Value::Number(average)),
    }
}

fn text_tool(
    tool: TextTool,
    value: Value,
    args: Vec<Value>,
    span: Span,
) -> Result<Value, Diagnostic> {
    let text_of = |value: &Value| match value {
        Value::Text(text) => Ok(text.clone()),
        _ => Err(internal(span, "a text tool got something that isn't text")),
    };
    let answer = match tool {
        TextTool::Length => {
            Value::Number(Decimal::from_int(text_of(&value)?.chars().count() as i128))
        }
        TextTool::Trim => Value::Text(text_of(&value)?.trim().to_string()),
        TextTool::Uppercase => Value::Text(text_of(&value)?.to_uppercase()),
        TextTool::Lowercase => Value::Text(text_of(&value)?.to_lowercase()),
        TextTool::Contains => match &value {
            Value::List(items) => Value::Bool(items.contains(&args[0])),
            _ => Value::Bool(text_of(&value)?.contains(&text_of(&args[0])?)),
        },
        TextTool::StartsWith => Value::Bool(text_of(&value)?.starts_with(&text_of(&args[0])?)),
        TextTool::EndsWith => Value::Bool(text_of(&value)?.ends_with(&text_of(&args[0])?)),
        TextTool::Join => {
            let Value::List(items) = &value else {
                return Err(internal(span, "join got something that isn't a list"));
            };
            let shown: Vec<String> = items.iter().map(Value::to_string).collect();
            Value::Text(shown.join(&text_of(&args[0])?))
        }
        TextTool::Replace => {
            let old = text_of(&args[0])?;
            if old.is_empty() {
                return Err(Diagnostic::new(
                    span,
                    "replace needs the text to look for, but it was empty when this line ran.\n\
                     Check that it isn't \"\" before replacing.",
                ));
            }
            Value::Text(text_of(&value)?.replace(&old, &text_of(&args[1])?))
        }
    };
    Ok(answer)
}

/// `split line by ","`: the pieces between each separator, in order.
fn split_text(text: &str, separator: Value, span: Span) -> Result<Value, Diagnostic> {
    let Value::Text(separator) = separator else {
        return Err(internal(span, "split got a separator that isn't text"));
    };
    if separator.is_empty() {
        return Err(Diagnostic::new(
            span,
            "split needs the text between the pieces, but it was empty when this line ran.\n\
             Check that it isn't \"\" before splitting.",
        ));
    }
    Ok(Value::List(
        text.split(separator.as_str())
            .map(|piece| Value::Text(piece.to_string()))
            .collect(),
    ))
}

/// The records in order of one field, or the items themselves when they aren't records.
/// Those with the same value keep their order.
fn sort_by(
    list: Value,
    field: Option<&str>,
    mut highest: bool,
    span: Span,
) -> Result<Value, Diagnostic> {
    let Value::List(items) = list else {
        return Err(internal(span, "a sort of something that isn't a list"));
    };
    let mut keyed = Vec::with_capacity(items.len());
    for item in items {
        let key = match (&item, field) {
            (Value::Record(_), Some(field)) => record_field(&item, field, span)?,
            // `prices sorted by highest`: the word is the order, not a field.
            (_, field) => {
                highest = field == Some("highest");
                item.clone()
            }
        };
        keyed.push((key, item));
    }
    keyed.sort_by(|(left, _), (right, _)| {
        let order = order_of(left, right);
        if highest {
            order.reverse()
        } else {
            order
        }
    });
    Ok(Value::List(
        keyed.into_iter().map(|(_, item)| item).collect(),
    ))
}

/// How two values of one kind compare when sorting. Text is in alphabetical order,
/// with capital and small letters together.
fn order_of(left: &Value, right: &Value) -> std::cmp::Ordering {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.cmp(right),
        (Value::Money { amount: left, .. }, Value::Money { amount: right, .. }) => left.cmp(right),
        (Value::Text(left), Value::Text(right)) => left
            .to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right)),
        _ => crate::clock::compare(left, right).unwrap_or(std::cmp::Ordering::Equal),
    }
}

fn add_amounts(left: Decimal, right: Decimal, span: Span) -> Result<Decimal, Diagnostic> {
    left.checked_add(right).map_err(|_| {
        Diagnostic::new(
            span,
            "This sum is too big for a Quill number.\n\
             Numbers can have up to 38 digits in total, before and after the point.",
        )
    })
}

/// `found` opens into the value it holds. `missing` is left out.
fn present(value: Value) -> Option<Value> {
    match value {
        Value::Missing => None,
        Value::Found(inner) => Some(*inner),
        other => Some(other),
    }
}

/// The records named by `field`, each of which has `nested`, from a record or a list of records.
fn gather(source: Value, field: &str, nested: &str, span: Span) -> Result<Value, Diagnostic> {
    let lists = match &source {
        Value::Record(_) => vec![record_field(&source, field, span)?],
        Value::List(items) => {
            let mut lists = Vec::new();
            for item in items {
                lists.push(record_field(item, field, span)?);
            }
            lists
        }
        _ => {
            return Err(internal(
                span,
                "data from something that isn't a record or a list",
            ))
        }
    };
    let mut records = Vec::new();
    for list in lists {
        let Value::List(items) = list else {
            return Err(internal(span, "a list of records that wasn't a list"));
        };
        for item in items {
            record_field(&item, nested, span)?;
            records.push(item);
        }
    }
    Ok(Value::List(records))
}

fn record_field(record: &Value, name: &str, span: Span) -> Result<Value, Diagnostic> {
    if matches!(record, Value::Date(_) | Value::Time(_)) {
        return crate::clock::field(record, name)
            .ok_or_else(|| internal(span, "a field a date or time doesn't have"));
    }
    let Value::Record(fields) = record else {
        return Err(internal(span, "a field of something that isn't a record"));
    };
    fields
        .iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value.clone())
        .ok_or_else(|| {
            Diagnostic::new(
                span,
                format!(
                    "This record has no field called {name}.\n\
                     Its fields are {}.",
                    fields
                        .iter()
                        .map(|(field, _)| field.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
        })
}

/// The value in a slot, read where it is.
fn stored(frame: &Frame, slot: usize, span: Span) -> Result<&Value, Diagnostic> {
    frame
        .slots
        .get(slot)
        .and_then(Option::as_ref)
        .ok_or_else(|| internal(span, "a value was read before it was set"))
}

fn pop(stack: &mut Vec<Value>, span: Span) -> Result<Value, Diagnostic> {
    stack
        .pop()
        .ok_or_else(|| internal(span, "the value stack is empty"))
}

fn pop_number(stack: &mut Vec<Value>, span: Span) -> Result<Decimal, Diagnostic> {
    match pop(stack, span)? {
        Value::Number(number) => Ok(number),
        _ => Err(internal(
            span,
            "a calculation got something that isn't a number",
        )),
    }
}

fn pop_bool(stack: &mut Vec<Value>, span: Span) -> Result<bool, Diagnostic> {
    match pop(stack, span)? {
        Value::Bool(value) => Ok(value),
        _ => Err(internal(span, "a condition wasn't true or false")),
    }
}

/// A mistake in Quill itself, reported instead of panicking.
fn internal(span: Span, what: &str) -> Diagnostic {
    Diagnostic::new(
        span,
        format!(
            "Quill made an internal mistake running this line ({what}).\n\
             This is a bug in Quill, not in your code. Please report it."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compiles `source` and finds its function `name`.
    fn function_in(source: &str, name: &str) -> (Chunk, usize) {
        let program = crate::parser::parse(&crate::lexer::lex(source).unwrap()).unwrap();
        let chunk = crate::compiler::compile(&program).unwrap();
        let index = chunk
            .functions
            .iter()
            .position(|function| function.name == name)
            .unwrap();
        (chunk, index)
    }

    const FOREVER: &str = "fn forever() -> number\n  var total = 0\n  for i in 1..1000000000000\n    set total = total + i\n  return total\n";

    #[test]
    fn a_call_with_a_limit_stops_a_loop_that_doesnt_end() {
        let (chunk, index) = function_in(FOREVER, "forever");
        let started = Instant::now();
        let problem = call_function(
            &chunk,
            index,
            Vec::new(),
            &mut Vec::new(),
            Some(Duration::from_millis(100)),
        )
        .unwrap_err();
        assert!(
            problem
                .message
                .contains("hadn't finished, so Quill stopped it"),
            "{}",
            problem.message
        );
        assert!(
            matches!(problem.line, 3 | 4),
            "the problem points inside the loop, not at line {}",
            problem.line
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_call_that_finishes_in_time_gives_its_answer() {
        let source = "fn small() -> number\n  var total = 0\n  for i in 1..1000\n    set total = total + i\n  return total\n";
        let (chunk, index) = function_in(source, "small");
        let answer = call_function(
            &chunk,
            index,
            Vec::new(),
            &mut Vec::new(),
            Some(Duration::from_secs(5)),
        );
        assert_eq!(answer.unwrap(), Some(number("500500")));
    }

    #[test]
    fn a_check_passes_when_the_call_fails_that_way() {
        let half = "fn half(n: number) -> number\n  fails Odd, TooBig\n  when\n    n > 100 -> fail TooBig \"{n} is over 100\"\n    n % 2 == 1 -> fail Odd\n  return n / 2\nfn show(x: text)\n  fails Empty\n  when\n    x == \"\" -> fail Empty\n  say x\n";
        // Nothing is left behind, so the lines after the check still work.
        let good = "check half(3) fails Odd\ncheck half(300) fails TooBig \"300 is over 100\"\ncheck show(\"\") fails Empty\ncheck \"no\" as list of number fails Invalid\nsay \"done\"\n";
        assert_eq!(run_source(&format!("{half}{good}")).unwrap(), "done\n");

        let why = |line: &str| {
            let problem = run_source(&format!("{half}{line}\n")).unwrap_err();
            assert_eq!(problem.line, 12);
            problem.message
        };
        assert_eq!(
            why("check half(4) fails Odd"),
            "This check failed.\nhalf(4) has to fail with Odd, but it gave back 2."
        );
        assert_eq!(
            why("check half(300) fails Odd"),
            "This check failed.\n\
             half(300) has to fail with Odd, but it failed with TooBig (300 is over 100)."
        );
        assert_eq!(
            why("check half(3) fails TooBig"),
            "This check failed.\nhalf(3) has to fail with TooBig, but it failed with Odd."
        );
        assert_eq!(
            why("check half(300) fails TooBig \"too big\""),
            "This check failed.\nhalf(300) failed with TooBig, but for another reason.\n\
             Its reason is \"300 is over 100\", and this check expects \"too big\"."
        );
        assert_eq!(
            why("--- example: show(\"\") fails Empty \"x\""),
            "This example failed.\nshow(\"\") failed with Empty, but for another reason.\n\
             Its reason is \"Empty\", and this example expects \"x\"."
        );
    }

    #[test]
    fn a_check_of_a_failure_works_inside_a_function_that_calls_itself() {
        assert_eq!(
            run_source(
                "fn down(n: number) -> number\n  fails Below\n  when\n    n < 0 -> fail Below\n    n == 0 -> check down(n - 1) fails Below\n  return n\nsay down(0)\n  on Below -> say \"below\"\n"
            )
            .unwrap(),
            "0\n"
        );
    }

    #[test]
    fn a_function_that_calls_itself_with_try_passes_its_failure_on() {
        let down = "fn down(n: number) -> number\n  fails Low, Other\n  when\n    n == 0 -> fail Low \"zero\"\n  below = try down(n - 1)\n  say \"carried on\"\n  return below\n";
        assert_eq!(
            run_source(&format!(
                "{down}answer = down(3)\n  on Low why -> say why\n  on Other -> say \"other\"\n"
            ))
            .unwrap(),
            "zero\n"
        );
        assert_eq!(
            run_source(&format!("{down}check down(3) fails Low \"zero\"\n")).unwrap(),
            ""
        );
    }

    #[test]
    fn a_loop_creates_its_names_again_on_every_pass() {
        assert_eq!(
            run_source(
                "for n in 1..3\n  var own = 0\n  for m in 1..n\n    step = n * m\n    set own = own + step\n  say own\n"
            )
            .unwrap(),
            "1\n6\n18\n"
        );
        // The name can be used again after the loop, for something else.
        assert_eq!(
            run_source(
                "for name in list \"Amina\", \"Kofi\"\n  hello = \"Hi {name}\"\n  when\n    name == \"Kofi\" -> say hello\nhello = 5\nsay hello\n"
            )
            .unwrap(),
            "Hi Kofi\n5\n"
        );
        // A call that fails can be handled as its answer is named.
        assert_eq!(
            run_source(
                "fn half(n: number) -> number\n  fails Odd\n  when\n    n % 2 == 1 -> fail Odd\n  return n / 2\nfor n in 1..3\n  h = half(n)\n    on Odd -> 0\n  say h\n"
            )
            .unwrap(),
            "0\n1\n0\n"
        );
    }

    #[test]
    fn whole_numbers_are_tested_where_they_arrive() {
        let half = "fn half(n: whole number) -> whole number\n  return n / 2\n";
        assert_eq!(run_source(&format!("{half}say half(4)\n")).unwrap(), "2\n");
        assert_eq!(
            run_source(&format!("{half}say half(5)\n"))
                .unwrap_err()
                .message,
            "half gives back a whole number, but result is 2.5.\n\
             The mistake is inside half: it was about to give back a value that isn't whole. \
             round gives a whole number, or write number to take any number."
        );
        assert_eq!(
            run_source(&format!("{half}say half(5 / 2)\n"))
                .unwrap_err()
                .message,
            "half takes n as a whole number, but n is 2.5.\n\
             The call on line 3 gave half a value that isn't whole. \
             round gives a whole number, or write number to take any number."
        );

        let guest = "type Guest\n  tickets: whole number where 1..10\n";
        let made = run_source(&format!("{guest}g = Guest tickets = 5 / 2\n")).unwrap_err();
        assert!(made
            .message
            .starts_with("A Guest takes tickets as a whole number, but tickets is 2.5."));
        let range = run_source(&format!("{guest}g = Guest tickets = 5 * 4\n")).unwrap_err();
        assert!(range
            .message
            .starts_with("A Guest takes tickets from 1 through 10, but tickets is 20."));
        let plain = run_source(&format!(
            "{guest}fn f(g: Guest) -> number\n  return g.tickets\nsay f(record tickets = 5 / 2)\n"
        ))
        .unwrap_err();
        assert!(plain
            .message
            .starts_with("f takes g.tickets as a whole number, but g.tickets is 2.5."));
    }

    #[test]
    fn whole_numbers_are_tested_inside_lists_and_maybes() {
        let all = "fn all(ns: list of whole number, m: maybe whole number) -> number\n  return count of ns\n";
        assert_eq!(
            run_source(&format!(
                "{all}say all((list 1, 2), missing)\nsay all((list 1), found 3)\n"
            ))
            .unwrap(),
            "2\n1\n"
        );
        let list = run_source(&format!("{all}say all((list 1, 5 / 2), missing)\n")).unwrap_err();
        assert!(list
            .message
            .starts_with("all takes ns as a list of whole number, but ns is list 1, 2.5."));
        let maybe = run_source(&format!("{all}say all((list 1), found 5 / 2)\n")).unwrap_err();
        assert!(maybe
            .message
            .starts_with("all takes m as maybe whole number, but m is"));
    }

    #[test]
    fn the_limit_is_said_in_seconds_with_a_longer_one_to_try() {
        let thirty = too_long(span(), Duration::from_secs(30)).message;
        assert!(thirty.contains("more than 30 seconds"), "{thirty}");
        assert!(thirty.contains("QUILL_ROUTE_SECONDS=60"), "{thirty}");
        let one = too_long(span(), Duration::from_secs(1)).message;
        assert!(one.contains("more than 1 second "), "{one}");
    }

    fn number(written: &str) -> Value {
        Value::Number(Decimal::parse(written).unwrap())
    }

    /// Compiles and runs Quill source, returning what it printed.
    fn run_source(source: &str) -> Result<String, Diagnostic> {
        let program = crate::parser::parse(&crate::lexer::lex(source).unwrap()).unwrap();
        let chunk = crate::compiler::compile(&program).unwrap();
        output(&chunk)
    }

    fn span() -> Span {
        Span {
            file: 0,
            line: 1,
            column: 1,
            length: 1,
        }
    }

    fn chunk(code: Vec<Op>, constants: Vec<Value>, slot_count: usize) -> Chunk {
        Chunk {
            spans: vec![span(); code.len()],
            code,
            constants,
            records: Vec::new(),
            picks: Vec::new(),
            functions: Vec::new(),
            contracts: Vec::new(),
            failing: Vec::new(),
            slot_count,
            ..Chunk::default()
        }
    }

    fn output(chunk: &Chunk) -> Result<String, Diagnostic> {
        let mut out = Vec::new();
        run(chunk, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn runs_the_lines_under_a_case() {
        let source = "fn price(item: text) -> maybe number\n  when\n    item == \"bread\" -> return found 3\n    else -> return missing\n\
fn describe(item: text) -> text\n  when price(item)\n    found p ->\n      doubled = p * 2\n      return \"{item} {doubled}\"\n    missing ->\n      say \"looked\"\n      return \"{item} none\"\n\
say describe(\"bread\")\nsay describe(\"milk\")\n\
var total = 0\nfor n in 1..4\n  when\n    n > 2 ->\n      big = n * 10\n      set total = total + big\n    else -> set total = total + n\nsay total\n";
        assert_eq!(
            run_source(source).unwrap(),
            "bread 6\nlooked\nmilk none\n73\n"
        );
    }

    #[test]
    fn says_constants() {
        let chunk = chunk(
            vec![Op::Constant(0), Op::Say, Op::Constant(1), Op::Say],
            vec![
                Value::Text("Hello".to_string()),
                Value::Number(Decimal::parse("0.10").unwrap()),
            ],
            0,
        );
        assert_eq!(output(&chunk).unwrap(), "Hello\n0.10\n");
    }

    #[test]
    fn stores_and_loads_values() {
        let chunk = chunk(
            vec![
                Op::Constant(0),
                Op::Store(0),
                Op::Load(0),
                Op::Say,
                Op::Load(0),
                Op::Say,
            ],
            vec![Value::Text("twice".to_string())],
            1,
        );
        assert_eq!(output(&chunk).unwrap(), "twice\ntwice\n");
    }

    #[test]
    fn broken_bytecode_is_an_error_not_a_panic() {
        let cases = vec![
            chunk(vec![Op::Say], vec![], 0),
            chunk(vec![Op::Constant(3)], vec![], 0),
            chunk(vec![Op::Load(0)], vec![], 1),
            chunk(
                vec![Op::Constant(0), Op::Store(5)],
                vec![Value::Number(Decimal::parse("1").unwrap())],
                0,
            ),
        ];
        for case in cases {
            let err = output(&case).unwrap_err();
            assert!(err.message.contains("internal mistake"), "{}", err.message);
        }
    }

    #[test]
    fn a_check_passes_quietly_when_both_sides_match() {
        let chunk = chunk(
            vec![
                Op::Constant(0),
                Op::Constant(1),
                Op::Check {
                    op: Comparison::Equal,
                    example: false,
                },
            ],
            vec![Value::Text("Hi".to_string()), Value::Text("Hi".to_string())],
            0,
        );
        assert_eq!(output(&chunk).unwrap(), "");
    }

    #[test]
    fn a_failed_check_names_both_sides() {
        let chunk = chunk(
            vec![
                Op::Constant(0),
                Op::Constant(1),
                Op::Check {
                    op: Comparison::Equal,
                    example: false,
                },
            ],
            vec![
                Value::Text("Hi".to_string()),
                Value::Text("Bye".to_string()),
            ],
            0,
        );
        let err = output(&chunk).unwrap_err();
        assert!(err.message.contains("This check failed"));
        assert!(err.message.contains("\"Hi\""));
        assert!(err.message.contains("\"Bye\""));
    }

    #[test]
    fn an_example_wont_compare_text_with_a_number() {
        let chunk = chunk(
            vec![
                Op::Constant(0),
                Op::Constant(1),
                Op::Check {
                    op: Comparison::Equal,
                    example: true,
                },
            ],
            vec![
                Value::Text("Hi".to_string()),
                Value::Number(Decimal::parse("1").unwrap()),
            ],
            0,
        );
        let err = output(&chunk).unwrap_err();
        assert!(err.message.contains("This example compares text"));
        assert!(err.message.contains("a number"));
    }

    #[test]
    fn closed_output_is_reported() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "pipe closed",
                ))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let chunk = chunk(
            vec![Op::Constant(0), Op::Say],
            vec![Value::Text("x".into())],
            0,
        );
        let err = run(&chunk, &mut Closed).unwrap_err();
        assert!(err.message.contains("couldn't print"));
    }

    #[test]
    fn arithmetic_is_exact() {
        assert_eq!(run_source("say 0.1 + 0.2").unwrap(), "0.3\n");
        assert_eq!(run_source("say 100 * 1.05").unwrap(), "105.00\n");
        assert_eq!(
            run_source("say 7 % 3\nsay 10 / 4\nsay -2 - 3").unwrap(),
            "1\n2.5\n-5\n"
        );
        assert_eq!(
            run_source("say 1 + 2 * 3\nsay (1 + 2) * 3").unwrap(),
            "7\n9\n"
        );
    }

    #[test]
    fn comparisons_and_logic() {
        assert_eq!(
            run_source("say 2 < 3\nsay 0.10 == 0.1\nsay \"a\" != \"a\"\nsay not (1 > 2) and true")
                .unwrap(),
            "true\ntrue\nfalse\ntrue\n"
        );
    }

    #[test]
    fn and_stops_before_dividing_by_zero() {
        assert_eq!(
            run_source("var n = 0\nsay n != 0 and 10 / n > 1\nsay n == 0 or 10 / n > 1").unwrap(),
            "false\ntrue\n"
        );
    }

    #[test]
    fn values_inside_text() {
        assert_eq!(
            run_source("name = \"Amina\"\nn = 2\nsay \"Hi {name}, {n * 3} {n > 1}\"").unwrap(),
            "Hi Amina, 6 true\n"
        );
    }

    #[test]
    fn var_changes_with_set() {
        assert_eq!(
            run_source(
                "var visits = 0\nset visits = visits + 1\nset visits = visits + 1\nsay visits"
            )
            .unwrap(),
            "2\n"
        );
    }

    #[test]
    fn when_runs_the_first_true_case() {
        let program = "n = 15\nwhen\n  n % 15 == 0 -> say \"FizzBuzz\"\n  n % 3 == 0 -> say \"Fizz\"\n  else -> say n";
        assert_eq!(run_source(program).unwrap(), "FizzBuzz\n");
        let program = "n = 7\nwhen\n  n % 3 == 0 -> say \"Fizz\"\n  else -> say n\nsay \"done\"";
        assert_eq!(run_source(program).unwrap(), "7\ndone\n");
        let program = "n = 7\nwhen\n  n > 10 -> say \"big\"\nsay \"done\"";
        assert_eq!(run_source(program).unwrap(), "done\n");
    }

    #[test]
    fn nested_when() {
        let program = "a = true\nb = false\nwhen\n  a -> when\n    b -> say 1\n    else -> say 2\n  else -> say 3";
        assert_eq!(run_source(program).unwrap(), "2\n");
    }

    #[test]
    fn dividing_by_zero_while_running_is_explained() {
        let err = run_source("var n = 0\nsay 10 / n").unwrap_err();
        assert_eq!((err.line, err.column, err.length), (2, 5, 6));
        assert!(err
            .message
            .contains("This divides by zero, which has no answer"));
        let err = run_source("var n = 0\nsay 10 % n").unwrap_err();
        assert!(err.message.contains("remainder"));
    }

    #[test]
    fn numbers_that_grow_too_big_are_explained() {
        let big = "9".repeat(37);
        let err = run_source(&format!("say {big} * {big}")).unwrap_err();
        assert!(err.message.contains("too big for a Quill number"));
    }

    #[test]
    fn checks_with_other_comparisons() {
        assert_eq!(
            run_source("check 1 < 2\ncheck 2 >= 2\ncheck 1 != 2").unwrap(),
            ""
        );
        let err = run_source("check 3 < 2").unwrap_err();
        assert!(err
            .message
            .contains("This check failed.\n3 is not less than 2."));
        let err = run_source("check 1 != 1").unwrap_err();
        assert!(err.message.contains("Both sides are 1"));
    }

    #[test]
    fn broken_jumps_and_kinds_are_errors_not_panics() {
        let cases = vec![
            chunk(vec![Op::JumpIfFalse(0)], vec![], 0),
            chunk(
                vec![Op::Constant(0), Op::JumpIfFalse(0)],
                vec![number("1")],
                0,
            ),
            chunk(
                vec![Op::Constant(0), Op::Negate],
                vec![Value::Bool(true)],
                0,
            ),
            chunk(vec![Op::Join(2)], vec![], 0),
            chunk(
                vec![
                    Op::Constant(0),
                    Op::Constant(1),
                    Op::Compare(Comparison::Less),
                ],
                vec![number("1"), Value::Text("x".into())],
                0,
            ),
        ];
        for case in cases {
            let err = output(&case).unwrap_err();
            assert!(err.message.contains("internal mistake"), "{}", err.message);
        }
        // A jump past the end just ends the program.
        assert_eq!(output(&chunk(vec![Op::Jump(99)], vec![], 0)).unwrap(), "");
    }

    #[test]
    fn a_for_loop_counts_through_both_ends() {
        assert_eq!(run_source("for i in 1..3\n  say i").unwrap(), "1\n2\n3\n");
        assert_eq!(
            run_source("var total = 0\nfor i in 1..3\n  set total = total + i\nsay total").unwrap(),
            "6\n"
        );
        assert_eq!(
            run_source("i = 10\nfor i in 1..2\n  say i\nsay i").unwrap(),
            "1\n2\n10\n"
        );
        assert_eq!(
            run_source("for i in 3..1\n  say i\nsay \"done\"").unwrap(),
            "done\n"
        );
        assert_eq!(run_source("for i in -1..1\n  say i").unwrap(), "-1\n0\n1\n");
    }

    #[test]
    fn a_list_keeps_values_in_order_and_counts_from_one() {
        assert_eq!(
            run_source("hobbies = list \"coding\", \"reading\", \"traveling\"\nsay hobbies\nsay hobbies at 1\nsay hobbies at 3").unwrap(),
            "coding, reading, traveling\ncoding\ntraveling\n"
        );
        assert_eq!(
            run_source("hobbies = list \"coding\", \"reading\"\nfor hobby in hobbies\n  say hobby")
                .unwrap(),
            "coding\nreading\n"
        );
        let err = run_source("hobbies = list \"coding\"\nsay hobbies at 2").unwrap_err();
        assert!(err.message.contains("past the end"));
        let err = run_source("empty = list of text\nsay empty at 1").unwrap_err();
        assert!(err.message.contains("empty"));
    }

    #[test]
    fn a_record_keeps_named_fields() {
        let source = "\
address = record
  street = \"123 Main St\"
  city = \"Anytown\"
say address.city
say address";
        assert_eq!(
            run_source(source).unwrap(),
            "Anytown\nstreet: 123 Main St\ncity: Anytown\n"
        );
        assert_eq!(
            run_source("var address = record city = \"Anytown\"\nset address.city = \"Springfield\"\nsay address.city").unwrap(),
            "Springfield\n"
        );
        assert_eq!(
            run_source("var hobbies = list \"coding\", \"reading\"\nset hobbies at 1 = \"writing\"\nsay hobbies").unwrap(),
            "writing, reading\n"
        );
    }

    #[test]
    fn a_function_can_be_called_and_can_call_itself() {
        assert_eq!(
            run_source("fn double(n: number) -> number\n  return n * 2\nsay double(21)").unwrap(),
            "42\n"
        );
        assert_eq!(
            run_source("fn greet(name: text)\n  say \"Hello, {name}\"\ngreet(\"Ngwang\")").unwrap(),
            "Hello, Ngwang\n"
        );
        assert_eq!(
            run_source(
                "fn fact(n: number) -> number\n  when\n    n <= 1 -> return 1\n    else -> return n * fact(n - 1)\nsay fact(5)"
            )
            .unwrap(),
            "120\n"
        );
    }

    #[test]
    fn money_maybe_and_failures() {
        assert_eq!(run_source("say 100 USD + 50 USD").unwrap(), "150 USD\n");
        assert_eq!(
            run_source(
                "fn find_price(name: text) -> maybe number\n  when\n    name == \"bread\" -> return found 2.50\n    else -> return missing\nwhen find_price(\"cake\")\n  found price -> say price\n  missing -> say \"none\""
            )
            .unwrap(),
            "none\n"
        );
        assert_eq!(
            run_source(
                "fn charge(amount: USD) -> text\n  fails Declined\n  when\n    amount <= 0 USD -> fail Declined\n    else -> return \"paid\"\nvar receipt = charge(0 USD)\n  on Declined -> say \"Card declined\"\nsay \"after\""
            )
            .unwrap(),
            "Card declined\n"
        );
    }

    #[test]
    fn get_and_sum_read_a_list_without_a_loop() {
        let roster = "\
sisters = record name = \"Nchang Sisters\", fee = 80000 USD
brass = record name = \"Bamenda Brass\", fee = 150000 USD
roster = list sisters, brass
say sum fee of roster
say get fee of roster
";
        assert_eq!(
            run_source(roster).unwrap(),
            "230000 USD\n80000 USD, 150000 USD\n"
        );
        let people = "\
sisters = record name = \"Nchang Sisters\", age = 24, fee = 80000 USD
brass = record name = \"Bamenda Brass\", age = 31, fee = 150000 USD
roster = list sisters, brass
people = get name, age, fee of roster
say (people at 1).name
say (people at 1).age
say (people at 2).fee
";
        assert_eq!(
            run_source(people).unwrap(),
            "Nchang Sisters\n24\n150000 USD\n"
        );
        let school = "\
school = record name = \"Harvard\", fees = 10000
data = get name, fees of school
say data.name
say data.fees
";
        assert_eq!(run_source(school).unwrap(), "Harvard\n10000\n");
        assert_eq!(
            run_source("school = record name = \"Harvard\", fees = 10000\nsay sum fees of school")
                .unwrap(),
            "10000\n"
        );
    }

    #[test]
    fn sum_leaves_out_a_missing_amount() {
        let source = "\
fn fee_for(name: text) -> maybe USD
  when
    name == \"Quiet Hour\" -> return missing
    else -> return found 40000 USD
quiet = record name = \"Quiet Hour\", fee = fee_for(\"Quiet Hour\")
drums = record name = \"Market Drums\", fee = fee_for(\"Market Drums\")
roster = list quiet, drums
say sum fee of roster
";
        assert_eq!(run_source(source).unwrap(), "40000 USD\n");
    }

    #[test]
    fn get_brings_embedded_records_from_one_place() {
        let source = "\
up = record place = \"Up Station\", acts = list \"Bamenda Brass\", \"Hilltop Duo\"
old = record place = \"Old Town\", acts = list \"Market Drums\"
roster = record bookings = list up, old
tonight = get bookings with acts in roster
say (tonight at 1).place
saturday = record day = \"Saturday\", bookings = list up
sunday = record day = \"Sunday\", bookings = list old
nights = list saturday, sunday
all = get bookings with acts in nights
say (all at 2).place
";
        assert_eq!(run_source(source).unwrap(), "Up Station\nOld Town\n");
    }

    #[test]
    fn sum_of_and_average_of_read_the_items_of_a_list() {
        for (source, said) in [
            ("say sum of list 0.1, 0.2\n", "0.3\n"),
            ("say sum of list 2 USD, 3.50 USD\n", "5.50 USD\n"),
            ("say sum of list of number\n", "0\n"),
            ("say \"In all {sum of list 1, 2}\"\n", "In all 3\n"),
            ("say average of list 2, 3.50\n", "2.75\n"),
            // Rounded to cents, as the average of a field is.
            ("say average of list 1 USD, 1 USD, 0 USD\n", "0.67 USD\n"),
            // A missing item isn't counted either.
            (
                "fn big(n: number) -> maybe number\n  when\n    n > 1 -> return found n\n    \
                 else -> return missing\n\
                 fn typical(ns: list of maybe number) -> number\n  return average of ns\n\
                 say typical(list big(1), big(2), big(3))\n",
                "2.5\n",
            ),
            // An empty list of money is zero in its currency.
            (
                "fn till(fees: list of USD) -> USD\n  return sum of fees\n\
                 item = record fee = 2 USD\nitems = list item\n\
                 say till(get fee of items where fee > 9 USD)\n",
                "0 USD\n",
            ),
            // A missing item is left out.
            (
                "fn big(n: number) -> maybe number\n  when\n    n > 1 -> return found n\n    \
                 else -> return missing\n\
                 fn total(ns: list of maybe number) -> number\n  return sum of ns\n\
                 say total(list big(1), big(2), big(3))\n",
                "5\n",
            ),
        ] {
            let program = crate::parser::parse(&crate::lexer::lex(source).unwrap()).unwrap();
            crate::checker::check(&program).unwrap();
            let chunk = crate::compiler::compile(&program).unwrap();
            assert_eq!(output(&chunk).unwrap(), said, "{source}");
        }
    }

    #[test]
    fn an_average_of_an_empty_list_stops() {
        let stopped = run_source("prices = list of number\nsay average of prices\n").unwrap_err();
        assert!(stopped
            .message
            .starts_with("There is nothing to average: prices has no amounts."));
    }

    #[test]
    fn an_empty_sum_of_money_keeps_the_currency() {
        let source = "\
fn fee_for(name: text) -> maybe USD
  return missing
quiet = record name = \"Quiet Hour\", fee = fee_for(\"Quiet Hour\")
roster = list quiet
say sum fee of roster
";
        assert_eq!(run_source(source).unwrap(), "0 USD\n");
    }

    const CLASS: &str = "\
amina = record name = \"Amina\", score = 80, fee = 500 USD
omar = record name = \"omar\", score = 64, fee = 450 USD
john = record name = \"John\", score = 45, fee = 401 USD
students = list amina, omar, john
";

    #[test]
    fn count_and_average_read_a_list_without_a_loop() {
        let source = format!(
            "{CLASS}say count of students\nsay count of students where score >= 50\n\
             say average score of students\nsay average fee of students\n\
             say count of list of number"
        );
        assert_eq!(run_source(&source).unwrap(), "3\n2\n63\n450.33 USD\n0\n");
    }

    #[test]
    fn an_average_leaves_out_a_missing_amount_and_needs_one() {
        let source = "\
fn fee_for(name: text) -> maybe USD
  when
    name == \"Quiet Hour\" -> return missing
    else -> return found 40000 USD
quiet = record name = \"Quiet Hour\", fee = fee_for(\"Quiet Hour\")
drums = record name = \"Market Drums\", fee = fee_for(\"Market Drums\")
roster = list quiet, drums
say average fee of roster
say average fee of list quiet
";
        let problem = run_source(source).unwrap_err();
        assert!(problem.message.contains("nothing to average"));
        assert!(problem.message.contains("list quiet has no fee"));
    }

    #[test]
    fn sorted_puts_a_plain_list_in_order() {
        for (value, said) in [
            ("list 10, 9, 2.5 sorted", "2.5, 9, 10"),
            ("list 10, 9, 2.5 sorted by highest", "10, 9, 2.5"),
            ("list 10, 9, 2.5 sorted by lowest", "2.5, 9, 10"),
            (
                "list \"omar\", \"Amina\", \"John\" sorted",
                "Amina, John, omar",
            ),
            ("list 5 USD, 2 USD sorted by highest", "5 USD, 2 USD"),
            (
                "list date \"2026-12-04\", date \"2025-01-31\" sorted",
                "2025-01-31, 2026-12-04",
            ),
            ("count of (list of number sorted)", "0"),
            ("(list 3, 1 sorted) at 1", "1"),
            ("sum of list 3, 1 sorted", "4"),
            ("join (list \"b\", \"a\" sorted) with \"-\"", "a-b"),
        ] {
            let said = format!("{said}\n");
            assert_eq!(
                run_source(&format!("say {value}\n")).unwrap(),
                said,
                "{value}"
            );
        }
    }

    #[test]
    fn sorted_by_puts_records_in_order_and_keeps_ties() {
        let source = format!(
            "{CLASS}say get name of students sorted by score\n\
             say get name of students sorted by highest fee\n\
             say get name of students sorted by name\n\
             tie = record name = \"Tie\", score = 64, fee = 1 USD\n\
             say get name of list amina, omar, tie sorted by score"
        );
        assert_eq!(
            run_source(&source).unwrap(),
            "John, omar, Amina\nAmina, omar, John\nAmina, John, omar\nomar, Tie, Amina\n"
        );
    }

    #[test]
    fn seed_makes_random_and_pick_stable() {
        let output = run_source(
            "seed 1\nsay random 1..10\nsay pick from list \"a\", \"b\", \"c\"\nsay hash \"desk\"\n",
        )
        .unwrap();
        assert_eq!(
            output,
            "9\na\n49be417ad74080a0031b636b44cfc26fdd0065492d6cd3b033960c4414955cf7\n"
        );
        let again =
            run_source("seed 1\nsay random 1..10\nsay pick from list \"a\", \"b\", \"c\"\n")
                .unwrap();
        assert_eq!(again, "9\na\n");
    }

    #[test]
    fn text_tools_shape_and_test_text() {
        let source = "\
clean = trim \"  Amina Okafor \"
say \"[{clean}]\"
say length of clean
say length of \"café\"
say uppercase clean
say lowercase clean
say clean contains \"Oka\"
say clean starts with \"Am\"
say clean ends with \"far\"
say replace \"-\" with \" \" in \"INV-2026-001\"
";
        assert_eq!(
            run_source(source).unwrap(),
            "[Amina Okafor]\n12\n4\nAMINA OKAFOR\namina okafor\ntrue\ntrue\nfalse\nINV 2026 001\n"
        );
    }

    #[test]
    fn split_cuts_text_and_join_puts_it_back() {
        let source = "\
parts = split \"Amina,80,,paid\" by \",\"
say count of parts
say parts at 3
say join parts with \" / \"
say join list 3, 12.50, 7 with \" | \"
hobbies = list \"coding\", \"reading\"
say hobbies contains \"coding\"
say hobbies contains \"chess\"
";
        assert_eq!(
            run_source(source).unwrap(),
            "4\n\nAmina / 80 /  / paid\n3 | 12.50 | 7\ntrue\nfalse\n"
        );
    }

    #[test]
    fn an_empty_separator_stops_while_running() {
        let source = "\
var comma = \",\"
set comma = \"\"
say split \"a,b\" by comma
";
        let problem = run_source(source).unwrap_err();
        assert!(problem.message.contains("it was empty when this line ran"));
    }

    const WITHDRAW: &str = "\
fn withdraw(balance: USD, amount: USD) -> USD
  require amount > 0 USD
  ensure result >= 0 USD
  return balance - amount
";

    #[test]
    fn contracts_that_hold_change_nothing() {
        let source = format!("{WITHDRAW}say withdraw(100 USD, 30 USD)\n");
        assert_eq!(run_source(&source).unwrap(), "70 USD\n");
    }

    #[test]
    fn a_broken_require_names_the_value_and_the_call() {
        let source = format!("{WITHDRAW}say \"before\"\nsay withdraw(100 USD, -5 USD)\n");
        let problem = run_source(&source).unwrap_err();
        assert_eq!(problem.line, 2);
        assert_eq!(
            problem.message,
            "withdraw requires amount > 0 USD, but amount is -5 USD.\n\
             The call on line 6 gave withdraw a value it doesn't accept. \
             Check the value before calling withdraw."
        );
    }

    #[test]
    fn a_value_outside_a_range_stops_the_call() {
        let source = "fn book(guests: number where 1..500) -> text\n  return \"Booked {guests}\"\nsay book(1)\nsay book(500)\nn = 501\nsay book(n)\n";
        let problem = run_source(source).unwrap_err();
        assert_eq!(problem.line, 1);
        assert_eq!(
            problem.message,
            "book takes guests from 1 through 500, but guests is 501.\n\
             The call on line 6 gave book a value outside that range. \
             Check the value before calling book."
        );
        let money = "fn pay(amount: USD where 1 USD..100 USD) -> USD\n  return amount\nbig = 101 USD\nsay pay(big)\n";
        let problem = run_source(money).unwrap_err();
        assert!(problem
            .message
            .starts_with("pay takes amount from 1 USD through 100 USD"));
    }

    #[test]
    fn where_reads_each_item_of_a_plain_list_as_it() {
        let before = "xs = list 5, 1, 4, 2\nlimit = 2\nnames = list \"Amina\", \"Omar\"\n\
                      tip = record amount = 3\ntips = list tip\n";
        for (value, said) in [
            ("xs where it > limit", "5, 4"),
            ("xs where it > 1 and it < 5", "4, 2"),
            ("xs where it % 2 == 0 sorted", "2, 4"),
            ("xs where it > 1 where it < 5", "4, 2"),
            ("xs where it > 100", "an empty list"),
            ("sum of xs where it > limit", "9"),
            ("count of xs where it > limit", "2"),
            ("names where it starts with \"A\"", "Amina"),
            ("list true, false, true where it", "true, true"),
            ("list 5 USD, 2 USD where it > 3 USD", "5 USD"),
            // An inner list has its own it, and the outer one is back after it.
            ("xs where it < sum of (xs where it > 4) and it > 1", "4, 2"),
            (
                "get amount of tips where amount < sum of (xs where it > 4)",
                "3",
            ),
        ] {
            let source = format!("{before}say {value}\n");
            assert_eq!(run_source(&source).unwrap(), format!("{said}\n"), "{value}");
        }
        // A value called it is hidden inside where, and the same afterwards.
        let hidden = "it = 7\nxs = list 1, 9\nsay xs where it > 5\nsay it\n";
        assert_eq!(run_source(hidden).unwrap(), "9\n7\n");
        // A field called it is still the field.
        let field = "a = record it = 1\nb = record it = 2\nrows = list a, b\nsay get it of rows where it > 1\n";
        assert_eq!(run_source(field).unwrap(), "2\n");
        let inside = "fn big(ns: list of number, low: number) -> list of number\n  return ns where it > low\nsay big((list 1, 5, 9), 4)\n";
        assert_eq!(run_source(inside).unwrap(), "5, 9\n");
    }

    #[test]
    fn where_keeps_the_records_that_match() {
        let roster = "a = record name = \"Amina\", score = 80, fee = 500 USD, paid = true\no = record name = \"Omar\", score = 64, fee = 300 USD, paid = false\nj = record name = \"John\", score = 45, fee = 200 USD, paid = false\nstudents = list a, o, j\n";
        let source = format!(
            "{roster}say get name of students where score >= 50\n\
             say sum fee of students where paid == false\n\
             say get name of students where score >= 50 where paid == false\n\
             say students where score > 100\n\
             score = 1000\n\
             say get name of students where score >= 70\n\
             say score\n\
             for s in students where paid\n  say s.name\n"
        );
        assert_eq!(
            run_source(&source).unwrap(),
            "Amina, Omar\n500 USD\nOmar\nan empty list\nAmina\n1000\nAmina\n"
        );
    }

    #[test]
    fn a_type_keeps_its_rules() {
        let types =
            "type Booking\n  venue: text\n  guests: number where 1..500\n  note: maybe text\n";
        let source = format!("{types}fn seats(b: Booking) -> number\n  return b.guests\nb = Booking venue = \"Hall\", guests = 120, note = missing\nsay seats(b)\nsay b\n");
        assert_eq!(
            run_source(&source).unwrap(),
            "120\nvenue: Hall\nguests: 120\nnote: missing\n"
        );
        let made = format!(
            "{types}n = 400 + 200\nb = Booking venue = \"Hall\", guests = n, note = missing\n"
        );
        let problem = run_source(&made).unwrap_err();
        assert_eq!(
            problem.message,
            "A Booking takes guests from 1 through 500, but guests is 600.\n\
             A Booking can't be made with a value outside that range. \
             Check the value before making the Booking."
        );
        let plain = format!("{types}fn seats(b: Booking) -> number\n  return b.guests\nr = record venue = \"x\", guests = 9000, note = missing\nsay seats(r)\n");
        let problem = run_source(&plain).unwrap_err();
        assert!(problem
            .message
            .starts_with("seats takes b.guests from 1 through 500, but b.guests is 9000."));
    }

    #[test]
    fn a_share_with_many_digits_counts_in_full() {
        // These shares have more digits than split had room for, so they counted as zero
        // and the money went to the others.
        let source = "a = 1 / 3 * 0.1\nb = 2 / 3 * 0.1\nsay split 1000 USD by list a, b, 0.1\nsay split 1000 USD by list 3000000000000000000, 10\n";
        assert_eq!(
            run_source(source).unwrap(),
            "166.67 USD, 333.33 USD, 500 USD\n1000 USD, 0 USD\n"
        );
        // Only shares that counted as zero used to divide by zero, and crash.
        let source = "say split 1000 USD by list 1000000000000000000000000, 0\n";
        assert_eq!(run_source(source).unwrap(), "1000 USD, 0 USD\n");
    }

    #[test]
    fn split_refuses_more_parts_than_fit_in_memory() {
        let problem = run_source("say split 100 USD into 20368547758083\n").unwrap_err();
        assert!(problem
            .message
            .starts_with("split makes at most 1,000,000 parts, but this asks for 20368547758083."));
        run_source("parts = split 100 USD into 1000000\n").unwrap();
    }

    #[test]
    fn money_never_loses_a_cent() {
        let source = "say split 100 USD into 3\nsay split -100 USD into 3\nsay split 1000 USD by list 70, 30\nsay split 10000 XAF into 3\nsay round 10.125 USD to cents\nsay 20% of 500 USD\nsay convert 100 USD to EUR at 0.92\nsay 100 USD * 0.90\nsay 7.5 USD\n";
        assert_eq!(
            run_source(source).unwrap(),
            "33.34 USD, 33.33 USD, 33.33 USD\n-33.33 USD, -33.33 USD, -33.34 USD\n700 USD, 300 USD\n3334 XAF, 3333 XAF, 3333 XAF\n10.12 USD\n100 USD\n92 EUR\n90 USD\n7.50 USD\n"
        );
        let part = run_source("say split 10.005 USD into 2\n").unwrap_err();
        assert!(part
            .message
            .starts_with("split shares out whole cents, but 10.005 USD"));
        let shares = run_source("n = 0 - 3\nsay split 10 USD by list n, 1\n").unwrap_err();
        assert!(shares.message.contains("the shares are list -3, 1"));
    }

    #[test]
    fn round_half_up_matches_javascript() {
        let source = "fee = 12345 AED * 0.001\nsay round fee to cents\nsay round half up fee to cents\nsay round half up 10.124 USD to cents\nsay round half up 0 - 2.5\nsay round half up 2.5\nhalf = 3\nsay half\n";
        assert_eq!(
            run_source(source).unwrap(),
            "12.34 AED\n12.35 AED\n10.12 USD\n-2\n3\n3\n"
        );
    }

    #[test]
    fn json_is_read_into_a_type_and_written_back() {
        let source = "type Booking\n  venue: text\n  guests: number where 1..500\nok = \"\\{\\\"venue\\\": \\\"Hall\\\", \\\"guests\\\": 120\\}\" as Booking\n  on Invalid -> Booking venue = \"none\", guests = 1\nsay ok.venue\nbad = \"\\{\\\"venue\\\": \\\"Hall\\\", \\\"guests\\\": 900\\}\" as Booking\n  on Invalid -> Booking venue = \"refused\", guests = 1\nsay bad.venue\nsay json(ok)\n";
        assert_eq!(
            run_source(source).unwrap(),
            "Hall\nrefused\n{\"venue\":\"Hall\",\"guests\":120}\n"
        );
    }

    #[test]
    fn a_broken_ensure_blames_the_function() {
        let source = format!("{WITHDRAW}say withdraw(10 USD, 30 USD)\n");
        let problem = run_source(&source).unwrap_err();
        assert_eq!(problem.line, 3);
        assert_eq!(
            problem.message,
            "withdraw ensures result >= 0 USD, but result is -20 USD.\n\
             The mistake is inside withdraw: it was about to give back a value \
             that breaks its own ensure."
        );
    }

    #[test]
    fn ensure_is_checked_at_every_return() {
        let source = "\
fn grade(score: number) -> text
  ensure result != \"\"
  when
    score >= 50 -> return \"pass\"
  return \"\"
say grade(80)
say grade(10)
";
        let problem = run_source(source).unwrap_err();
        assert_eq!(problem.line, 2);
        assert!(
            problem.message.contains("but result is \"\""),
            "{}",
            problem.message
        );
    }

    #[test]
    fn a_broken_contract_lists_every_name_it_read() {
        let source = "\
fn split_bill(total: number, people: number) -> number
  require people > 0 and total >= people
  return total / people
say split_bill(3, 5)
";
        let problem = run_source(source).unwrap_err();
        assert!(
            problem.message.starts_with(
                "split_bill requires people > 0 and total >= people, but people is 5 and total is 3.\n"
            ),
            "{}",
            problem.message
        );
    }

    #[test]
    fn a_value_called_result_in_the_body_is_left_alone() {
        let source = "\
fn double(n: number) -> number
  ensure result == n * 2
  result = n + n
  return result
say double(4)
";
        assert_eq!(run_source(source).unwrap(), "8\n");
    }

    const CHARGE: &str = "fn charge(amount: USD) -> text
  fails Declined, NetworkDown
  when
    amount <= 0 USD -> fail Declined
    amount > 1000 USD -> fail NetworkDown
  return \"paid\"
";

    #[test]
    fn on_with_a_value_carries_on() {
        let source = format!(
            "{CHARGE}receipt = charge(0 USD)\n  on Declined -> \"declined\"\n  on NetworkDown -> \"offline\"\nsay receipt\nsay \"after\"\n"
        );
        assert_eq!(run_source(&source).unwrap(), "declined\nafter\n");
    }

    #[test]
    fn on_with_a_value_is_skipped_when_the_call_succeeds() {
        let source = format!(
            "{CHARGE}var receipt = \"none\"\nset receipt = charge(5 USD)\n  on Declined -> \"declined\"\n  on NetworkDown -> \"offline\"\nsay receipt\n"
        );
        assert_eq!(run_source(&source).unwrap(), "paid\n");
    }

    #[test]
    fn a_value_and_a_stop_can_share_a_call() {
        let source = format!(
            "{CHARGE}receipt = charge(2000 USD)\n  on Declined -> \"declined\"\n  on NetworkDown -> say \"Try again\"\nsay \"never\"\n"
        );
        assert_eq!(run_source(&source).unwrap(), "Try again\n");
    }

    #[test]
    fn on_with_a_value_inside_a_function() {
        let source = format!(
            "{CHARGE}fn safe(amount: USD) -> text\n  receipt = charge(amount)\n    on Declined -> \"no\"\n    on NetworkDown -> \"later\"\n  return receipt\nsay safe(0 USD)\nsay safe(2000 USD)\nsay safe(5 USD)\n"
        );
        assert_eq!(run_source(&source).unwrap(), "no\nlater\npaid\n");
    }

    #[test]
    fn when_gives_the_value_of_the_first_true_case() {
        let source = "\
fn grade(score: number) -> text
  return when
    score >= 70 -> \"A\"
    score >= 50 -> \"Pass\"
    else -> \"Fail\"
say grade(90)
say grade(64)
say grade(10)
fee = when
  grade(90) == \"A\" -> 100 USD
  else -> 0 USD
say fee
say when
  fee > 50 USD -> \"high\"
  else -> \"low\"
";
        assert_eq!(
            run_source(source).unwrap(),
            "A\nPass\nFail\n100 USD\nhigh\n"
        );
    }

    #[test]
    fn when_can_give_a_maybe() {
        let source = "\
fn positive(n: number) -> maybe number
  return when
    n > 0 -> found n
    else -> missing
when positive(-2)
  found n -> say n
  missing -> say \"none\"
";
        assert_eq!(run_source(source).unwrap(), "none\n");
    }

    #[test]
    fn an_example_above_a_function_tests_it() {
        let source = "\
--- Adds 5% VAT to a price.
--- example: with_vat(100 USD) == 105 USD
fn with_vat(price: USD) -> USD
  return price * 1.05
say with_vat(20 USD)
";
        assert_eq!(run_source(source).unwrap(), "21 USD\n");
        let wrong = source.replace("== 105 USD", "== 106 USD");
        let problem = run_source(&wrong).unwrap_err();
        assert_eq!(problem.line, 2);
        assert!(problem.message.contains("An example passes only when"));
    }

    #[test]
    fn add_puts_an_item_at_the_end_of_a_list() {
        let source =
            "var names = list of text\nfor i in 1..3\n  add \"n{i}\" to names\nsay names\n\
var shop = record items = list \"a\"\nadd \"b\" to shop.items\nsay shop.items\n\
var groups = list (list 1), (list 2)\nadd 9 to groups at 2\nsay count of groups\nsay groups at 2\n";
        assert_eq!(run_source(source).unwrap(), "n1, n2, n3\na, b\n2\n2, 9\n");
    }

    #[test]
    fn a_long_list_is_walked_without_copying_it() {
        // Copying the list on each pass would take minutes here, not a moment.
        let source = "type Guest\n  points: number\n  name: text\ntype Pool\n  each: number\n  guests: list of Guest\n\
fn total(pool: Pool) -> number\n  var sum_so_far = 0\n  for guest in pool.guests\n    set sum_so_far = sum_so_far + guest.points * pool.each\n  return sum_so_far\n\
var guests = list of Guest\nfor n in 1..20000\n  add (Guest points = n, name = \"a guest\") to guests\n\
say count of guests\nsay (guests at 20000).points\nsay total(Pool each = 2, guests = guests)\nsay count of guests where points > 19990\n";
        let started = Instant::now();
        assert_eq!(run_source(source).unwrap(), "20000\n20000\n400020000\n10\n");
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn changing_a_list_leaves_the_one_it_came_from() {
        let source = "first = list 1, 2\nvar second = first\nadd 3 to second\nset second at 1 = 9\nsay first\nsay second\n\
var third = list 1, 2\nfor n in third\n  add n * 10 to third\nsay third\n";
        assert_eq!(run_source(source).unwrap(), "1, 2\n9, 2, 3\n1, 2, 10, 20\n");
    }

    #[test]
    fn plus_joins_two_lists_in_order() {
        let source =
            "first = list 1, 2\nsecond = list 3\nboth = first + second\nsay both\nsay first\n\
var none = list of number\nset none = none + first\nsay none\n";
        assert_eq!(run_source(source).unwrap(), "1, 2, 3\n1, 2\n1, 2\n");
    }

    #[test]
    fn a_function_named_add_is_still_called() {
        let source = "fn add(a: number, b: number) -> number\n  return a + b\nsay add(1, 2)\n";
        assert_eq!(run_source(source).unwrap(), "3\n");
    }

    #[test]
    fn a_when_on_a_choice_runs_its_case() {
        let source = "type Status is one of pending, paid, refunded\n\
fn label(s: Status) -> text\n  when s\n    pending -> return \"waiting\"\n    paid, refunded -> return \"done\"\n\
for s in list Status.pending, Status.paid, Status.refunded\n  say \"{s} {label(s)}\"\n\
when Status.refunded\n  paid -> say \"thanks\"\n  else ->\n    note = \"not paid\"\n    say note\n\
check Status.paid == Status.paid\ncheck Status.paid != Status.pending\n";
        assert_eq!(
            run_source(source).unwrap(),
            "pending waiting\npaid done\nrefunded done\nnot paid\n"
        );
    }

    #[test]
    fn a_failure_carries_its_reason_to_the_on_line() {
        let source = "fn charge(amount: USD) -> text\n  fails Declined\n  when\n    amount <= 0 USD -> fail Declined \"the amount is {amount}\"\n    amount > 100 USD -> fail Declined\n    else -> return \"paid\"\n\
fn pay(amount: USD) -> text\n  fails Declined\n  return try charge(amount)\n\
fn again(amount: USD) -> text\n  fails Declined\n  receipt = charge(amount)\n    on Declined -> fail Declined\n  return receipt\n\
a = charge(0 USD)\n  on Declined why -> why\nsay a\n\
b = pay(-1 USD)\n  on Declined why -> \"try: {why}\"\nsay b\n\
c = again(0 USD)\n  on Declined why -> \"again: {why}\"\nsay c\n\
d = charge(200 USD)\n  on Declined why -> why\nsay d\n\
type Booking\n  guests: number where 1..500\n\
e = \"\"\"\\{\"guests\": 900\\}\"\"\" as Booking\n  on Invalid why -> say why\n";
        assert_eq!(
            run_source(source).unwrap(),
            "the amount is 0 USD\ntry: the amount is -1 USD\nagain: the amount is 0 USD\nDeclined\n\
guests is 900, but it has to be from 1 through 500\n"
        );
    }

    #[test]
    fn a_when_on_a_value_gives_the_matching_case() {
        let source = "type Status is one of draft, sent, paid\n\
fn label(s: Status) -> text\n  return when s\n    draft -> \"new\"\n    paid, sent -> \"out\"\n\
fn price(name: text) -> maybe number\n  return when\n    name == \"bread\" -> found 2\n    else -> missing\n\
say label(Status.draft)\nsay label(Status.paid)\n\
a = when price(\"bread\")\n  found p -> p * 3\n  missing -> 0\n\
b = when price(\"cake\")\n  found p -> p\n  missing -> 0\nsay a + b\n\
c = when Status.sent\n  draft -> 1\n  else -> 2\nsay c\n";
        assert_eq!(run_source(source).unwrap(), "new\nout\n6\n2\n");
    }

    #[test]
    fn average_by_gives_each_group_its_average() {
        let source = "a = record city = \"Oslo\", fee = 30 USD\nb = record city = \"Lagos\", fee = 100 USD\n\
c = record city = \"Lagos\", fee = 51 USD\nall = list a, b, c\n\
for row in average fee of all by city\n  say \"{row.city} {row.fee}\"\n";
        assert_eq!(
            run_source(source).unwrap(),
            "Oslo 30 USD\nLagos 75.50 USD\n"
        );
        let source = "fn fee(n: number) -> maybe number\n  when\n    n == 0 -> return missing\n    else -> return found n\n\
a = record city = \"Oslo\", fee = fee(0)\nall = list a\nsay average fee of all by city\n";
        let problem = run_source(source).unwrap_err();
        assert!(problem.message.starts_with(
            "There is nothing to average for city \"Oslo\": every fee there is missing."
        ));
    }

    #[test]
    fn equals_missing_asks_whether_a_maybe_is_there() {
        let source = "fn city(id: number) -> maybe text\n  when\n    id == 1 -> return missing\n    else -> return found \"Oslo\"\n\
a = record id = 1, city = city(1)\nb = record id = 2, city = city(2)\nall = list a, b\n\
say count of all where city != missing\nsay city(1) == missing\nsay missing != city(2)\n\
for row in count of all by city\n  say \"{row.city} {row.count}\"\n";
        assert_eq!(run_source(source).unwrap(), "1\ntrue\ntrue\nOslo 1\n");
    }

    #[test]
    fn a_list_of_records_shows_one_record_on_each_line() {
        let source =
            "a = record city = \"Oslo\", fee = 30 USD\nb = record city = \"Lagos\", fee = 1 USD\n\
all = list a, b\nsay all\ndesk = record name = \"Front\", boss = a, team = all\nsay desk\n\
say \"{a} / {all}\"\nsay list 1, 2\n";
        assert_eq!(
            run_source(source).unwrap(),
            "city: Oslo, fee: 30 USD\ncity: Lagos, fee: 1 USD\n\
name: Front\nboss: (city: Oslo, fee: 30 USD)\nteam: (city: Oslo, fee: 30 USD), (city: Lagos, fee: 1 USD)\n\
city: Oslo, fee: 30 USD / (city: Oslo, fee: 30 USD), (city: Lagos, fee: 1 USD)\n1, 2\n"
        );
    }

    #[test]
    fn with_makes_a_changed_copy_and_leaves_the_record() {
        let source = "hall = record venue = \"Hall\", guests = 120, note = missing\n\
done = hall with guests = hall.guests + 30, note = found \"paid\"\n\
say done.guests\nsay hall.guests\nsay done.venue\n";
        assert_eq!(run_source(source).unwrap(), "150\n120\nHall\n");
    }

    #[test]
    fn first_of_finds_one_or_is_missing() {
        let source = "a = record id = 1, name = \"Amina\"\nb = record id = 7, name = \"Omar\"\nall = list a, b\n\
when first of all where id == 7\n  found s -> say s.name\n  missing -> say \"none\"\n\
when first of all where id == 9\n  found s -> say s.name\n  missing -> say \"none\"\n\
var first = 2\nsay first\n";
        assert_eq!(run_source(source).unwrap(), "Omar\nnone\n2\n");
    }

    #[test]
    fn by_gives_one_row_for_each_group_in_order() {
        let source = "a = record city = \"Oslo\", fee = 300 USD\n\
b = record city = \"Lagos\", fee = 120 USD\nc = record city = \"Oslo\", fee = 80 USD\n\
orders = list a, b, c\n\
for row in sum fee of orders by city\n  say \"{row.city} {row.fee}\"\n\
for row in count of orders where fee > 100 USD by city\n  say \"{row.city} {row.count}\"\n\
none = orders where fee > 999 USD\nsay count of (sum fee of none by city)\n\
say split sum fee of orders by list 1, 1\n";
        assert_eq!(
            run_source(source).unwrap(),
            "Oslo 380 USD\nLagos 120 USD\nOslo 1\nLagos 1\n0\n250 USD, 250 USD\n"
        );
    }

    #[test]
    fn a_function_that_never_stops_calling_itself_is_stopped() {
        let mut out = Vec::new();
        let source = "fn f(n: number) -> number\n  return f(n + 1) + 1\n\nsay f(1)\n";
        let problem = crate::run_source(source, &mut out).unwrap_err().remove(0);
        assert_eq!(problem.line, 2);
        assert!(
            problem
                .message
                .starts_with("f was called while 10000 calls were still waiting"),
            "{}",
            problem.message
        );
    }

    #[test]
    fn a_function_may_call_itself_thousands_of_times() {
        let mut out = Vec::new();
        let source = "fn down(n: number) -> number\n  when\n    n == 0 -> return 0\n    else -> return down(n - 1) + 1\n\nsay down(9000)\n";
        crate::run_source(source, &mut out).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "9000\n");
    }
}
