//! The bytecode compiler: turns checked statements into instructions for the VM.

use std::collections::HashMap;

use crate::checker::WhereReads;
use crate::decimal::{Decimal, Rounding};
use crate::diagnostic::{Diagnostic, Span};
use crate::parser::IT;
use crate::parser::{
    Access, Arithmetic, Case, Comparison, Contract, Expr, ExprKind, Logic, Param, Part, Permission,
    Program, Recovery, RoundTo, SigKind, Statement, TextTool,
};
use crate::value::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    /// Push `constants[index]` onto the stack.
    Constant(usize),
    /// Pop the top of the stack into a value slot.
    Store(usize),
    /// Push a copy of a value slot.
    Load(usize),
    /// Pop the top of the stack and print it.
    Say,
    /// Pop two values and fail unless `left op right` is true.
    /// `example` is set when the check came from a doc example.
    Check {
        op: Comparison,
        example: bool,
    },
    /// Tests that the call that just ran failed as `check ... fails NAME` says. Pops
    /// what the call left. The number is a place in `Chunk::failing`.
    CheckFails(usize),
    /// Pop two numbers and push the result.
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    /// Pop a number and push it with the opposite sign.
    Negate,
    /// Pop true/false and push the opposite.
    Not,
    /// Pop two values and push whether `left op right` is true.
    Compare(Comparison),
    /// Pop this many values and push them joined into one text.
    Join(usize),
    /// Pop true/false, and jump to the instruction at this index if it was false.
    JumpIfFalse(usize),
    /// Continue at the instruction at this index.
    Jump(usize),
    /// Pop this many values and push them as a list. The first item was pushed first.
    List(usize),
    /// Pop one value for each field of `records[index]` and push the record.
    Record(usize),
    /// Pop a list and push how many items it has.
    Length,
    /// Pop a list and push its first item as found, or missing when it is empty.
    First,
    /// Pop an item and put it at the end of the list in a slot. It changes the slot, as
    /// `Store` does.
    Append(usize),
    /// Pop a number or money and push it rounded. `Places` pops the count of places first.
    Round {
        rule: Rounding,
        to: RoundStop,
    },
    /// Pop parts and an amount of money, and push the list of parts in whole cents.
    /// `by_shares`: the parts are a list of shares. Otherwise they are a count.
    Split {
        by_shares: bool,
    },
    /// Pop a rate and money, and push the money in the currency named by `constants[index]`.
    Convert(usize),
    /// Call Quill's own function `native::NATIVES[index]`. The arguments are on the stack.
    Native(usize),
    /// Pop JSON text and push it read as `shapes[index]`, or the failure Invalid.
    Read(usize),
    /// Pop a question, ask the model, and push the answer: text, or `asks[index]` when
    /// that is a shape. Or push the failure ModelFailed or Invalid.
    Ask(usize),
    /// Pop an index and a list, and push the item. Position 1 is the first item.
    GetAt,
    /// Push how many items the list in a slot has. This, `ItemOf` and `FieldOf` read the
    /// slot where it is. `Load` would copy the whole list or record first, so a loop over
    /// a long list would copy it on every pass.
    LengthOf(usize),
    /// Pop an index, and push that item of the list in a slot.
    ItemOf(usize),
    /// Push a field of the record in a slot. `name` is the constant with the field's name.
    FieldOf {
        slot: usize,
        name: usize,
    },
    /// Pop a new item, an index and a list, and push the list with that item replaced.
    SetAt,
    /// Pop a record and push `constants[index]`'s field. The constant is the field's name as text.
    GetField(usize),
    /// Pop a list of records and push a list of one field. A missing amount is left out.
    /// The constant is the field's name as text.
    Pluck(usize),
    /// Pop a list of records and push a list of records that keep `picks[index]`, in that order.
    Pick(usize),
    /// Pop a list of records and push the sum of one field. A missing amount is left out.
    /// `name` is the field, or `None` to add the items themselves. `currency` is the code when the field is money, so an empty list
    /// still has a currency.
    SumField {
        name: Option<usize>,
        currency: Option<usize>,
    },
    /// Pop a list of records and push one record for each value of the field `by`, in the
    /// order they first appear: that value, and the group's sum of `amount` (with `currency`
    /// as for `SumField`), or the group's `count` when `amount` is `None`.
    Group {
        by: usize,
        amount: Option<usize>,
        currency: Option<usize>,
        /// For an average instead of a sum: the list as written, for the message when a
        /// group has no amount.
        average: Option<usize>,
    },
    /// Pop a record or a list of records and push the list named by `outer`, after checking
    /// that each record has `inner`. Both constants are field names as text.
    Gather {
        outer: usize,
        inner: usize,
    },
    /// Pop a record or a list of records and push the average of one field. A missing amount
    /// is left out, and money is rounded to its smallest unit. `name` is the field, or `None`
    /// to average the items themselves. `list` is the list as it was written, for the problem when there is nothing to average.
    AverageField {
        name: Option<usize>,
        list: usize,
    },
    /// Pop the tool's values, then the text or list, and push the answer. The values were
    /// pushed in the order `ExprKind::Tool` holds them: the text first, then its `args`.
    Text(TextTool),
    /// Pop high, then low, and push a whole number from low through high.
    Random,
    /// Pop a list and push one of its items.
    PickFrom,
    /// Pop text and push its SHA-256 as hex.
    Hash,
    /// Pop `count` values and push the date, time or duration `part` makes of them.
    Clock {
        part: crate::clock::Part,
        count: usize,
    },
    /// Pop a whole number and fix later Random/PickFrom draws to follow from it.
    Seed,
    /// Pop a list and push it in order of the field `constants[name]` of each record, or of
    /// the items themselves when they aren't records.
    /// `highest` puts the highest first. Records with the same value keep their order.
    SortBy {
        name: Option<usize>,
        highest: bool,
    },
    /// Pop the request record and push `found` token or `missing` from Authorization: Bearer.
    Bearer,
    /// Pop a new value and a record, and push the record with that field replaced.
    /// The constant is the field's name as text.
    SetField(usize),
    /// Push a copy of the top value.
    Dup,
    /// Swap the top two values.
    Swap,
    /// Call `functions[index]`. The arguments are on the stack, first pushed first.
    Call(usize),
    /// Leave the current function. `true` when a value is given back, on top of the stack.
    Return(bool),
    /// Pop a value and push it wrapped as `found`.
    WrapFound,
    /// Push `missing`.
    MakeMissing,
    /// Pop a maybe. If it is missing, jump. If it is found, push the inner value.
    MatchFound(usize),
    /// Pop a failure name, then its reason, and leave the function with that failure.
    Fail,
    /// If the top value is the failure named by this constant, put its reason in its
    /// place and jump.
    OnFail(usize, usize),
    /// Pop the database's name, and open a transaction on it. A failure to open is
    /// pushed as a failure, like any other failed database call.
    Begin,
    /// Keep the changes of the open transaction. A failure is pushed as a failure.
    Commit,
    /// Undo the changes of the open transaction, if one is still open.
    Rollback,
    /// Pop true/false, and stop the program unless it is true.
    /// `contracts[index]` says which `require` or `ensure` it was.
    Contract(usize),
    /// Takes a value and leaves `true` when every number in it is whole.
    IsWhole,
}

/// `check charge(0 USD) fails Declined`, kept so the check can say what happened.
#[derive(Debug, Clone, PartialEq)]
pub struct Failing {
    /// The call as it was written.
    pub call: String,
    /// The failure it has to end with.
    pub name: String,
    /// Whether the reason it has to give is under the call's answer.
    pub reason: bool,
    /// Whether the call leaves a value when it doesn't fail.
    pub gives: bool,
    /// `true` when the check came from a doc example.
    pub example: bool,
}

/// Whose `whole number` a test is about.
struct Whole<'a> {
    /// The function or type.
    owner: &'a str,
    /// `true` for a function's result.
    ensure: bool,
    /// `true` for a field of a record as it is made.
    made: bool,
}

/// Where `Op::Round` stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RoundStop {
    Whole,
    Cents,
    Places,
}

/// A `require` or `ensure` line, kept so a broken one can say what happened.
#[derive(Debug, Clone, PartialEq)]
pub struct ContractInfo {
    /// The function the contract belongs to.
    pub function: String,
    /// `true` for `ensure`, `false` for `require`.
    pub ensure: bool,
    /// The condition as it was written.
    pub condition: String,
    /// For a parameter's `where`, its name and range: `("guests", "from 1 through 500")`.
    pub rule: Option<(String, String)>,
    /// For a `whole number`, its name and kind: `("guests", "a whole number")`.
    pub whole: Option<(String, String)>,
    /// The names the condition reads, with their slot in the function's frame.
    pub names: Vec<(String, usize)>,
    /// `true` when the rule is a type's, checked as a record of that type is made.
    /// `function` is then the type's name.
    pub made: bool,
}

/// A compiled function. Its jumps point into `code`, not the main program.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    pub arity: usize,
    /// `true` when the function gives a value back.
    pub returns: bool,
    /// Failure names this function can leave with.
    pub fails: Vec<String>,
    pub slot_count: usize,
    pub code: Vec<Op>,
    pub spans: Vec<Span>,
    /// The records of a type made in `code`, in order.
    pub made: Vec<Made>,
}

/// Where a record of a type is made, `Booking venue = "Hall"`: from the `Op::Record` at
/// `record`, through the tests of its fields' `where`, to the load at `end` that leaves
/// the record on the stack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Made {
    pub record: usize,
    pub end: usize,
}

/// A compiled program.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chunk {
    pub code: Vec<Op>,
    /// Where in the source each instruction came from, for runtime errors.
    pub spans: Vec<Span>,
    /// The records of a type made in `code`, in order.
    pub made: Vec<Made>,
    pub constants: Vec<Value>,
    /// Field names for each `Op::Record`, in the order the values were pushed.
    pub records: Vec<Vec<String>>,
    /// Field names for each `Op::Pick`, in the order they were written.
    pub picks: Vec<Vec<String>>,
    /// How many named values the program creates.
    pub slot_count: usize,
    pub functions: Vec<Function>,
    /// Every `require` and `ensure`, for `Op::Contract`.
    pub contracts: Vec<ContractInfo>,
    /// Every `check ... fails ...`.
    pub failing: Vec<Failing>,
    /// Every `permit` the program writes.
    pub permits: Vec<(Permission, String)>,
    /// Every `allow origin` the program writes.
    pub origins: Vec<String>,
    /// What each `as KIND` reads, for `Op::Read`.
    pub shapes: Vec<crate::json::Shape>,
    /// The kind each `ask` answers with, for `Op::Ask`. `None` is text.
    pub asks: Vec<Option<crate::json::Shape>>,
    /// The program's folder. Paths in it are counted from here.
    pub folder: String,
}

pub fn compile(program: &Program) -> Result<Chunk, Diagnostic> {
    let mut compiler = Compiler {
        sum_currencies: crate::checker::sum_currencies(program),
        where_reads: crate::checker::where_reads(program),
        types: crate::checker::program_types(program),
        chunk: Chunk::default(),
        code: Vec::new(),
        spans: Vec::new(),
        made: Vec::new(),
        slots: HashMap::new(),
        slot_count: 0,
        functions: HashMap::new(),
        failures: HashMap::new(),
        fn_returns: None,
        whole_result: None,
        fn_name: String::new(),
        ensures: Vec::new(),
        result_slot: None,
        halts: Vec::new(),
        transaction_jumps: None,
        caught: Vec::new(),
    };
    for statement in &program.statements {
        compiler.statement(statement)?;
    }
    let end = compiler.code.len();
    for index in compiler.halts {
        if let Some(Op::Jump(to)) = compiler.code.get_mut(index) {
            *to = end;
        }
    }
    compiler.chunk.code = compiler.code;
    compiler.chunk.spans = compiler.spans;
    compiler.chunk.made = compiler.made;
    compiler.chunk.slot_count = compiler.slot_count;
    Ok(compiler.chunk)
}

struct Compiler {
    /// Currency of each money `sum`, keyed by the span of the whole `sum`.
    sum_currencies: Vec<(Span, String)>,
    /// What each `where` condition reads from an item, found by the checker.
    where_reads: Vec<(Span, WhereReads)>,
    /// Every `type`, for the `where` rules of its fields.
    types: Vec<crate::checker::KnownType>,
    chunk: Chunk,
    /// Instructions for the code being compiled: the main program, or one function.
    code: Vec<Op>,
    spans: Vec<Span>,
    made: Vec<Made>,
    slots: HashMap<String, usize>,
    slot_count: usize,
    /// Function name to its index in `chunk.functions`.
    functions: HashMap<String, usize>,
    /// The failures each function can leave with, known before its body is compiled, so
    /// a function that calls itself with `try` passes them on.
    failures: HashMap<String, Vec<String>>,
    /// `Some` while compiling a function: whether that function gives a value back.
    fn_returns: Option<bool>,
    /// The kind a function gives back, when its numbers have to be whole.
    whole_result: Option<SigKind>,
    /// The name of the function being compiled, for its broken contracts.
    fn_name: String,
    /// The `ensure` lines of the function being compiled, checked at each `return`.
    ensures: Vec<Contract>,
    /// Where `return` keeps its value while the `ensure` lines read it as `result`.
    result_slot: Option<usize>,
    /// Jumps that should leave the whole program, patched once `code` is finished.
    halts: Vec<usize>,
    /// `Some` while compiling the lines of a `transaction`: the failure checks that
    /// jump to its rollback.
    transaction_jumps: Option<Vec<usize>>,
    /// While compiling an `on` line: the failure it handles and the slot holding its
    /// reason, so `fail Declined` there passes the same reason on.
    caught: Vec<(String, usize)>,
}

impl Compiler {
    fn statement(&mut self, statement: &Statement) -> Result<(), Diagnostic> {
        match statement {
            // The value a case of `when VALUE` gives stays on the stack, as the when's value.
            Statement::Give { value, .. } => self.expression(value)?,
            Statement::Say { value, span } => {
                self.expression(value)?;
                self.emit(Op::Say, *span);
            }
            Statement::Let {
                name,
                name_span,
                value,
                handlers,
                ..
            } => {
                self.expression(value)?;
                self.database_failure_check(*name_span);
                self.handlers(handlers, *name_span)?;
                let slot = self.slot_count;
                self.slot_count += 1;
                self.slots.insert(name.clone(), slot);
                self.emit(Op::Store(slot), *name_span);
            }
            Statement::Set {
                name,
                name_span,
                steps,
                value,
                handlers,
                ..
            } => {
                if !handlers.is_empty() && steps.is_empty() {
                    self.expression(value)?;
                    self.database_failure_check(*name_span);
                    self.handlers(handlers, *name_span)?;
                    let slot = self.slot(name, *name_span)?;
                    self.emit(Op::Store(slot), *name_span);
                    return Ok(());
                }
                let slot = self.slot(name, *name_span)?;
                if steps.is_empty() {
                    self.expression(value)?;
                    self.database_failure_check(*name_span);
                    self.emit(Op::Store(slot), *name_span);
                } else {
                    self.emit(Op::Load(slot), *name_span);
                    for step in &steps[..steps.len() - 1] {
                        self.emit(Op::Dup, *name_span);
                        self.get_step(step)?;
                    }
                    self.expression(value)?;
                    self.database_failure_check(*name_span);
                    self.set_step(steps.last().unwrap())?;
                    for step in steps[..steps.len() - 1].iter().rev() {
                        self.set_step(step)?;
                    }
                    self.emit(Op::Store(slot), *name_span);
                }
            }
            Statement::Add {
                item,
                name,
                name_span,
                steps,
                span,
            } => {
                if steps.is_empty() {
                    let slot = self.slot(name, *name_span)?;
                    self.expression(item)?;
                    self.emit(Op::Append(slot), *span);
                    return Ok(());
                }
                // `add 5 to shop.items` runs as `set shop.items = shop.items + list 5`.
                let mut list = Expr {
                    kind: ExprKind::Name(name.clone()),
                    span: *name_span,
                };
                for step in steps {
                    list = match step {
                        Access::Field { name, span } => Expr {
                            kind: ExprKind::Field {
                                record: Box::new(list),
                                name: name.clone(),
                                name_span: *span,
                            },
                            span: *span,
                        },
                        Access::At { index, span } => Expr {
                            kind: ExprKind::At {
                                list: Box::new(list),
                                index: Box::new(index.clone()),
                                at_span: *span,
                            },
                            span: *span,
                        },
                    };
                }
                let value = Expr {
                    kind: ExprKind::Arithmetic {
                        op: Arithmetic::Add,
                        left: Box::new(list),
                        right: Box::new(Expr {
                            kind: ExprKind::List {
                                items: vec![item.clone()],
                                empty: None,
                            },
                            span: item.span,
                        }),
                        op_span: *span,
                    },
                    span: *span,
                };
                self.statement(&Statement::Set {
                    name: name.clone(),
                    name_span: *name_span,
                    steps: steps.clone(),
                    value,
                    span: *span,
                    handlers: Vec::new(),
                })?;
            }
            Statement::Check {
                left,
                op,
                right,
                span,
                example,
            } => {
                self.expression(left)?;
                self.expression(right)?;
                self.emit(
                    Op::Check {
                        op: *op,
                        example: *example,
                    },
                    *span,
                );
            }
            Statement::CheckFails {
                call,
                name,
                reason,
                span,
                example,
                ..
            } => {
                if let Some(reason) = reason {
                    self.expression(reason)?;
                }
                self.expression(call)?;
                self.database_failure_check(*span);
                let gives = match &call.kind {
                    ExprKind::Call { name, .. } => self.gives_back(name),
                    _ => true,
                };
                let index = self.chunk.failing.len();
                self.chunk.failing.push(Failing {
                    call: call.to_string(),
                    name: name.clone(),
                    reason: reason.is_some(),
                    gives,
                    example: *example,
                });
                self.emit(Op::CheckFails(index), *span);
            }
            Statement::When { arms, .. } => {
                // Each case: test the condition, skip to the next case if false,
                // otherwise run the body and jump past the rest of the when.
                let mut to_end = Vec::new();
                for arm in arms {
                    match &arm.condition {
                        Some(condition) => {
                            self.expression(condition)?;
                            let skip = self.emit(Op::JumpIfFalse(0), arm.span);
                            self.statement(&arm.body)?;
                            to_end.push(self.emit(Op::Jump(0), arm.span));
                            self.patch(skip);
                        }
                        None => self.statement(&arm.body)?,
                    }
                }
                for jump in to_end {
                    self.patch(jump);
                }
            }
            Statement::For {
                name,
                name_span,
                start,
                end,
                body,
                span,
            } => {
                if end.is_none() {
                    return self.for_list(name, *name_span, start, body, *span);
                }
                let end = end.as_ref().unwrap();
                // Count from start through end, including both. The end is saved
                // once, so changing a name inside the loop doesn't move the finish.
                self.expression(start)?;
                let slot = self.slot_count;
                self.slot_count += 1;
                let previous = self.slots.insert(name.clone(), slot);
                self.emit(Op::Store(slot), *name_span);

                self.expression(end)?;
                let end_slot = self.slot_count;
                self.slot_count += 1;
                self.emit(Op::Store(end_slot), end.span);

                let loop_start = self.code.len();
                self.emit(Op::Load(slot), *name_span);
                self.emit(Op::Load(end_slot), end.span);
                self.emit(Op::Compare(Comparison::Greater), *span);
                let to_body = self.emit(Op::JumpIfFalse(0), *span);
                let leave = self.emit(Op::Jump(0), *span);
                self.patch(to_body);
                self.lines_of_their_own(body)?;
                self.emit(Op::Load(slot), *name_span);
                self.constant(Value::Number(Decimal::from_int(1)), *span);
                self.emit(Op::Add, *span);
                self.emit(Op::Store(slot), *name_span);
                let back = self.emit(Op::Jump(0), *span);
                if let Some(Op::Jump(to)) = self.code.get_mut(back) {
                    *to = loop_start;
                }
                self.patch(leave);

                match previous {
                    Some(old) => {
                        self.slots.insert(name.clone(), old);
                    }
                    None => {
                        self.slots.remove(name);
                    }
                }
            }
            Statement::Block { body, .. } => {
                self.lines_of_their_own(body)?;
            }
            Statement::Transaction {
                target,
                body,
                handler,
                span,
            } => self.transaction(target, body, handler.as_ref(), *span)?,
            Statement::Function { .. } => self.function(statement)?,
            Statement::Match {
                subject,
                arms,
                span,
            } => self.open_maybe(subject, arms, *span)?,
            Statement::Fail { name, reason, span } => {
                match reason {
                    Some(reason) => self.expression(reason)?,
                    None => match self.caught.iter().rev().find(|(caught, _)| caught == name) {
                        Some((_, slot)) => {
                            let slot = *slot;
                            self.emit(Op::Load(slot), *span);
                        }
                        None => self.constant(Value::Text(name.clone()), *span),
                    },
                }
                self.constant(Value::Text(name.clone()), *span);
                self.emit(Op::Fail, *span);
            }
            // A type only names fields. Records of it are made where they are written.
            Statement::Type { .. } => {}
            Statement::Bring { .. } => {}
            Statement::Permit { access, target, .. } => {
                self.chunk.permits.push((*access, target.clone()));
            }
            Statement::Allow { target, .. } => {
                self.chunk.origins.push(target.clone());
            }
            Statement::Seed { value, span } => {
                self.expression(value)?;
                self.emit(Op::Seed, *span);
            }
            Statement::Return { value, span } => match value {
                Some(value) => {
                    self.expression(value)?;
                    if let Some(slot) = self.result_slot {
                        self.emit(Op::Store(slot), *span);
                        if let Some(kind) = self.whole_result.clone() {
                            let owner = self.fn_name.clone();
                            let of = Whole {
                                owner: &owner,
                                ensure: true,
                                made: false,
                            };
                            self.whole(of, "result", slot, &kind, *span);
                        }
                        self.ensures()?;
                        self.emit(Op::Load(slot), *span);
                    }
                    self.emit(Op::Return(true), *span);
                }
                None => {
                    self.emit(Op::Return(false), *span);
                }
            },
            Statement::Call {
                name,
                name_span,
                args,
                handlers,
                span,
            } => {
                self.call(name, *name_span, args, *span)?;
                self.database_failure_check(*span);
                self.handlers(handlers, *span)?;
            }
        }
        Ok(())
    }

    fn expression(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        let span = expr.span;
        match &expr.kind {
            // Compiled as a when statement whose cases each leave one value.
            ExprKind::WhenOf { subject, arms } => self.open_maybe(subject, arms, span)?,
            ExprKind::When(arms) => {
                // Like a `when` statement, but each case leaves its value on the stack.
                // The checker makes sure the last case is `else`.
                let mut to_end = Vec::new();
                for arm in arms {
                    match &arm.condition {
                        Some(condition) => {
                            self.expression(condition)?;
                            let skip = self.emit(Op::JumpIfFalse(0), arm.span);
                            self.expression(&arm.value)?;
                            to_end.push(self.emit(Op::Jump(0), arm.span));
                            self.patch(skip);
                        }
                        None => self.expression(&arm.value)?,
                    }
                }
                for jump in to_end {
                    self.patch(jump);
                }
            }
            ExprKind::Text(text) => self.constant(Value::Text(text.clone()), span),
            ExprKind::Money { amount, currency } => match Decimal::parse(amount) {
                Some(amount) => self.constant(
                    Value::Money {
                        amount,
                        currency: currency.clone(),
                    },
                    span,
                ),
                None => return Err(too_many_digits(amount, span)),
            },
            ExprKind::Found(inner) => {
                self.expression(inner)?;
                self.emit(Op::WrapFound, span);
            }
            ExprKind::Missing => {
                self.emit(Op::MakeMissing, span);
            }
            ExprKind::Try(inner) => self.try_call(inner)?,
            ExprKind::Number(number) => match Decimal::parse(number) {
                Some(number) => self.constant(Value::Number(number), span),
                None => return Err(too_many_digits(number, span)),
            },
            ExprKind::Bool(value) => self.constant(Value::Bool(*value), span),
            ExprKind::Name(name) => {
                let slot = self.slot(name, span)?;
                self.emit(Op::Load(slot), span);
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    match part {
                        Part::Text(text) => self.constant(Value::Text(text.clone()), span),
                        Part::Value(value) => self.expression(value)?,
                    }
                }
                self.emit(Op::Join(parts.len()), span);
            }
            ExprKind::Group(inner) => self.expression(inner)?,
            ExprKind::Negate(inner) => {
                self.expression(inner)?;
                self.emit(Op::Negate, span);
            }
            ExprKind::Not(inner) => {
                self.expression(inner)?;
                self.emit(Op::Not, span);
            }
            ExprKind::Arithmetic {
                op, left, right, ..
            } => {
                self.expression(left)?;
                self.expression(right)?;
                let op = match op {
                    Arithmetic::Add => Op::Add,
                    Arithmetic::Subtract => Op::Subtract,
                    Arithmetic::Multiply => Op::Multiply,
                    Arithmetic::Divide => Op::Divide,
                    Arithmetic::Remainder => Op::Remainder,
                };
                self.emit(op, span);
            }
            ExprKind::Compare {
                op, left, right, ..
            } => {
                self.expression(left)?;
                self.expression(right)?;
                self.emit(Op::Compare(*op), span);
            }
            // `and` and `or` stop early, so `n != 0 and 10 / n > 1` never divides by zero.
            ExprKind::Logic {
                op: Logic::And,
                left,
                right,
                ..
            } => {
                self.expression(left)?;
                let left_false = self.emit(Op::JumpIfFalse(0), span);
                self.expression(right)?;
                let done = self.emit(Op::Jump(0), span);
                self.patch(left_false);
                self.constant(Value::Bool(false), span);
                self.patch(done);
            }
            ExprKind::Logic {
                op: Logic::Or,
                left,
                right,
                ..
            } => {
                self.expression(left)?;
                let left_false = self.emit(Op::JumpIfFalse(0), span);
                self.constant(Value::Bool(true), span);
                let done = self.emit(Op::Jump(0), span);
                self.patch(left_false);
                self.expression(right)?;
                self.patch(done);
            }
            ExprKind::List { items, .. } => {
                for item in items {
                    self.expression(item)?;
                }
                self.emit(Op::List(items.len()), span);
            }
            ExprKind::Record { fields } => {
                let names = fields.iter().map(|field| field.name.clone()).collect();
                for field in fields {
                    self.expression(&field.value)?;
                }
                let index = self.chunk.records.len();
                self.chunk.records.push(names);
                self.emit(Op::Record(index), span);
            }
            ExprKind::With { record, fields, .. } => {
                self.expression(record)?;
                for field in fields {
                    self.expression(&field.value)?;
                    let index = self.field_name(&field.name);
                    self.emit(Op::SetField(index), field.name_span);
                }
            }
            ExprKind::At { list, index, .. } => {
                if let Some(slot) = self.named_slot(list) {
                    self.expression(index)?;
                    self.emit(Op::ItemOf(slot), span);
                } else {
                    self.expression(list)?;
                    self.expression(index)?;
                    self.emit(Op::GetAt, span);
                }
            }
            ExprKind::Field { record, name, .. } => {
                // `Status.paid` is the choice, kept as its text.
                if let ExprKind::Name(type_name) = &record.kind {
                    if !self.slots.contains_key(type_name) && self.is_choice_type(type_name) {
                        self.constant(Value::Text(name.clone()), span);
                        return Ok(());
                    }
                }
                let index = self.field_name(name);
                if let Some(slot) = self.named_slot(record) {
                    self.emit(Op::FieldOf { slot, name: index }, span);
                } else {
                    self.expression(record)?;
                    self.emit(Op::GetField(index), span);
                }
            }
            ExprKind::Get { fields, list, .. } => {
                self.expression(list)?;
                if fields.len() == 1 {
                    let index = self.field_name(&fields[0].name);
                    self.emit(Op::Pluck(index), span);
                } else {
                    let names = fields.iter().map(|field| field.name.clone()).collect();
                    let index = self.chunk.picks.len();
                    self.chunk.picks.push(names);
                    self.emit(Op::Pick(index), span);
                }
            }
            ExprKind::Sum { list, .. }
            | ExprKind::Total {
                average: false,
                list,
                ..
            } => {
                self.expression(list)?;
                let name = match &expr.kind {
                    ExprKind::Sum { field, .. } => Some(self.field_name(field)),
                    _ => None,
                };
                let currency = self
                    .sum_currencies
                    .iter()
                    .find(|(sum_span, _)| *sum_span == span)
                    .map(|(_, code)| code.clone());
                let currency = currency.map(|code| self.field_name(&code));
                self.emit(Op::SumField { name, currency }, span);
            }
            ExprKind::Where {
                list, condition, ..
            } => self.filter(list, condition, span)?,
            ExprKind::Count { list, .. } => {
                if let Some(slot) = self.named_slot(list) {
                    self.emit(Op::LengthOf(slot), span);
                } else {
                    self.expression(list)?;
                    self.emit(Op::Length, span);
                }
            }
            ExprKind::First { list, .. } => {
                self.expression(list)?;
                self.emit(Op::First, span);
            }
            ExprKind::Grouped {
                amount,
                average,
                by,
                list,
                ..
            } => {
                let written = average.then(|| self.field_name(&list.to_string()));
                self.expression(list)?;
                let by = self.field_name(by);
                let amount = amount.as_ref().map(|(name, _)| self.field_name(name));
                let currency = self
                    .sum_currencies
                    .iter()
                    .find(|(sum_span, _)| *sum_span == span)
                    .map(|(_, code)| code.clone());
                let currency = currency.map(|code| self.field_name(&code));
                self.emit(
                    Op::Group {
                        by,
                        amount,
                        currency,
                        average: written,
                    },
                    span,
                );
            }
            ExprKind::Bearer { request, .. } => {
                self.expression(request)?;
                self.emit(Op::Bearer, span);
            }
            ExprKind::Tool {
                tool, value, args, ..
            } => {
                self.expression(value)?;
                for arg in args {
                    self.expression(arg)?;
                }
                self.emit(Op::Text(*tool), span);
            }
            ExprKind::Random { low, high, .. } => {
                self.expression(low)?;
                self.expression(high)?;
                self.emit(Op::Random, span);
            }
            ExprKind::PickFrom { list, .. } => {
                self.expression(list)?;
                self.emit(Op::PickFrom, span);
            }
            ExprKind::Hash { value, .. } => {
                self.expression(value)?;
                self.emit(Op::Hash, span);
            }
            ExprKind::Clock { part, args, .. } => {
                for arg in args {
                    self.expression(arg)?;
                }
                self.emit(
                    Op::Clock {
                        part: *part,
                        count: args.len(),
                    },
                    span,
                );
            }
            ExprKind::Average { list, .. }
            | ExprKind::Total {
                average: true,
                list,
                ..
            } => {
                self.expression(list)?;
                let name = match &expr.kind {
                    ExprKind::Average { field, .. } => Some(self.field_name(field)),
                    _ => None,
                };
                let written = self.field_name(&list.to_string());
                self.emit(
                    Op::AverageField {
                        name,
                        list: written,
                    },
                    span,
                );
            }
            ExprKind::Sorted {
                list,
                field,
                highest,
                ..
            } => {
                self.expression(list)?;
                let name = field.as_ref().map(|field| self.field_name(field));
                self.emit(
                    Op::SortBy {
                        name,
                        highest: *highest,
                    },
                    span,
                );
            }
            ExprKind::Typed { name, record, .. } => self.typed(name, record, span)?,
            ExprKind::Round { value, rule, to } => {
                self.expression(value)?;
                let to = match to {
                    RoundTo::Whole => RoundStop::Whole,
                    RoundTo::Cents => RoundStop::Cents,
                    RoundTo::Places(places) => {
                        self.expression(places)?;
                        RoundStop::Places
                    }
                };
                self.emit(Op::Round { rule: *rule, to }, span);
            }
            ExprKind::Split {
                amount,
                parts,
                by_shares,
            } => {
                self.expression(amount)?;
                self.expression(parts)?;
                self.emit(
                    Op::Split {
                        by_shares: *by_shares,
                    },
                    span,
                );
            }
            // `20% of fee` is `fee * 20 / 100`, which stays exact.
            ExprKind::Percent { percent, of, .. } => {
                self.expression(of)?;
                self.expression(percent)?;
                self.emit(Op::Multiply, span);
                self.constant(Value::Number(Decimal::from_int(100)), span);
                self.emit(Op::Divide, span);
            }
            ExprKind::Convert {
                amount,
                currency,
                rate,
                ..
            } => {
                self.expression(amount)?;
                self.expression(rate)?;
                let index = self.field_name(currency);
                self.emit(Op::Convert(index), span);
            }
            ExprKind::GetWith {
                field,
                nested,
                source,
                ..
            } => {
                self.expression(source)?;
                let outer = self.field_name(field);
                let inner = self.field_name(nested);
                self.emit(Op::Gather { outer, inner }, span);
            }
            ExprKind::Call {
                name,
                name_span,
                args,
            } => {
                self.call(name, *name_span, args, span)?;
                // Inside a transaction, a database call that fails goes straight to the
                // rollback, even from the middle of a calculation.
                if name == "query" || name == "change" {
                    self.database_failure_check(span);
                }
            }
        }
        Ok(())
    }

    /// Compiles a function into `chunk.functions` and remembers its index.
    fn function(&mut self, function: &Statement) -> Result<(), Diagnostic> {
        let Statement::Function {
            name,
            params,
            result,
            fails,
            contracts,
            body,
            span,
            ..
        } = function
        else {
            return Ok(());
        };
        let (name, returns, span) = (name.as_str(), result.is_some(), *span);
        let index = self.chunk.functions.len();
        self.functions.insert(name.to_string(), index);
        let fails: Vec<String> = fails.iter().map(|(name, _)| name.clone()).collect();
        self.failures.insert(name.to_string(), fails.clone());
        let saved_code = std::mem::take(&mut self.code);
        let saved_spans = std::mem::take(&mut self.spans);
        let saved_made = std::mem::take(&mut self.made);
        let saved_slots = std::mem::take(&mut self.slots);
        let saved_count = self.slot_count;
        self.slot_count = 0;
        let saved_returns = self.fn_returns;
        self.fn_returns = Some(returns);
        for param in params {
            let slot = self.slot_count;
            self.slot_count += 1;
            self.slots.insert(param.name.clone(), slot);
        }
        // Each whole number and where, then each require, is tested before the first
        // line runs.
        for (slot, param) in params.iter().enumerate() {
            if param.kind.is_whole() {
                let of = Whole {
                    owner: name,
                    ensure: false,
                    made: false,
                };
                self.whole(of, &param.name, slot, &param.kind, param.kind_span);
            }
            if let Some(rule) = &param.rule {
                let contract = Contract {
                    ensure: false,
                    condition: rule.condition(&param.name),
                    span: rule.span,
                };
                self.contract(name, &contract)?;
                if let Some(info) = self.chunk.contracts.last_mut() {
                    info.condition = format!("{} {rule}", param.name);
                    info.rule = Some((param.name.clone(), rule.range()));
                }
            }
        }
        // A parameter of a type keeps that type's rules, even when it was written as a
        // plain record.
        for (slot, param) in params.iter().enumerate() {
            if let SigKind::Named(type_name) = &param.kind {
                for field in self.type_fields(type_name) {
                    let shown = format!("{}.{}", param.name, field.name);
                    self.field_rules(name, slot, &field, &shown, false, param.kind_span)?;
                }
            }
        }
        for contract in contracts.iter().filter(|contract| !contract.ensure) {
            self.contract(name, contract)?;
        }
        let saved_ensures = std::mem::replace(
            &mut self.ensures,
            contracts
                .iter()
                .filter(|contract| contract.ensure)
                .cloned()
                .collect(),
        );
        let saved_result = self.result_slot.take();
        let saved_name = std::mem::replace(&mut self.fn_name, name.to_string());
        let whole_result = result.clone().filter(SigKind::is_whole);
        let saved_whole = std::mem::replace(&mut self.whole_result, whole_result);
        if returns && (!self.ensures.is_empty() || self.whole_result.is_some()) {
            self.result_slot = Some(self.fresh_slot());
        }
        let compiled = body
            .iter()
            .try_for_each(|statement| self.statement(statement));
        self.ensures = saved_ensures;
        self.result_slot = saved_result;
        self.whole_result = saved_whole;
        self.fn_name = saved_name;
        compiled?;
        if !returns {
            self.emit(Op::Return(false), span);
        }
        let function = Function {
            name: name.to_string(),
            arity: params.len(),
            returns,
            fails,
            slot_count: self.slot_count,
            code: std::mem::take(&mut self.code),
            spans: std::mem::take(&mut self.spans),
            made: std::mem::take(&mut self.made),
        };
        self.fn_returns = saved_returns;
        self.code = saved_code;
        self.spans = saved_spans;
        self.made = saved_made;
        self.slots = saved_slots;
        self.slot_count = saved_count;
        self.chunk.functions.push(function);
        Ok(())
    }

    /// Tests every `ensure` of the function being compiled, with `result` in its slot.
    fn ensures(&mut self) -> Result<(), Diagnostic> {
        let Some(slot) = self.result_slot else {
            return Ok(());
        };
        let name = self.fn_name.clone();
        let previous = self.slots.insert("result".to_string(), slot);
        let ensures = self.ensures.clone();
        let compiled = ensures
            .iter()
            .try_for_each(|contract| self.contract(&name, contract));
        match previous {
            Some(old) => self.slots.insert("result".to_string(), old),
            None => self.slots.remove("result"),
        };
        compiled
    }

    fn is_choice_type(&self, name: &str) -> bool {
        self.types
            .iter()
            .any(|known| known.name == name && !known.choices.is_empty())
    }

    fn type_fields(&self, name: &str) -> Vec<Param> {
        self.types
            .iter()
            .find(|known| known.name == name)
            .map(|known| known.fields.clone())
            .unwrap_or_default()
    }

    /// `Booking venue = "Town Hall", guests = 120`: the record, with its fields in the
    /// type's order, after each field's `where` is tested.
    fn typed(&mut self, name: &str, record: &Expr, span: Span) -> Result<(), Diagnostic> {
        let ExprKind::Record { fields } = &record.kind else {
            return Err(Diagnostic::new(
                span,
                "Quill made a typed record without its fields.",
            ));
        };
        let wanted = self.type_fields(name);
        let mut names = Vec::new();
        for field in &wanted {
            let Some(given) = fields.iter().find(|given| given.name == field.name) else {
                continue;
            };
            self.expression(&given.value)?;
            names.push(field.name.clone());
        }
        let index = self.chunk.records.len();
        self.chunk.records.push(names);
        let record = self.emit(Op::Record(index), span);
        let slot = self.fresh_slot();
        self.emit(Op::Store(slot), span);
        for field in &wanted {
            self.field_rules(name, slot, field, &field.name, true, span)?;
        }
        let end = self.emit(Op::Load(slot), span);
        self.made.push(Made { record, end });
        Ok(())
    }

    /// Tests one field's `whole number` and `where` on the record in `slot`. `shown`
    /// names the value in a broken rule: `guests`, or `booking.guests` for a parameter.
    fn field_rules(
        &mut self,
        owner: &str,
        slot: usize,
        field: &Param,
        shown: &str,
        made: bool,
        span: Span,
    ) -> Result<(), Diagnostic> {
        if field.rule.is_none() && !field.kind.is_whole() {
            return Ok(());
        }
        self.emit(Op::Load(slot), span);
        let index = self.field_name(&field.name);
        self.emit(Op::GetField(index), span);
        let value_slot = self.fresh_slot();
        self.emit(Op::Store(value_slot), span);
        if field.kind.is_whole() {
            let of = Whole {
                owner,
                ensure: false,
                made,
            };
            self.whole(of, shown, value_slot, &field.kind, span);
        }
        let Some(rule) = &field.rule else {
            return Ok(());
        };
        let previous = self.slots.insert(shown.to_string(), value_slot);
        let tested = self.expression(&rule.condition(shown));
        match previous {
            Some(old) => self.slots.insert(shown.to_string(), old),
            None => self.slots.remove(shown),
        };
        tested?;
        let contract = self.chunk.contracts.len();
        self.chunk.contracts.push(ContractInfo {
            function: owner.to_string(),
            ensure: false,
            condition: format!("{shown} {rule}"),
            rule: Some((shown.to_string(), rule.range())),
            whole: None,
            names: vec![(shown.to_string(), value_slot)],
            made,
        });
        self.emit(Op::Contract(contract), span);
        Ok(())
    }

    /// Tests that the value in `slot` is whole, or that every number in it is.
    fn whole(&mut self, of: Whole, shown: &str, slot: usize, kind: &SigKind, span: Span) {
        self.emit(Op::Load(slot), span);
        self.emit(Op::IsWhole, span);
        let contract = self.chunk.contracts.len();
        self.chunk.contracts.push(ContractInfo {
            function: of.owner.to_string(),
            ensure: of.ensure,
            condition: format!("{shown}: {}", kind.written()),
            rule: None,
            whole: Some((shown.to_string(), kind.whole_kind())),
            names: vec![(shown.to_string(), slot)],
            made: of.made,
        });
        self.emit(Op::Contract(contract), span);
    }

    /// Pushes the condition and tests it with `Op::Contract`.
    fn contract(&mut self, function: &str, contract: &Contract) -> Result<(), Diagnostic> {
        self.expression(&contract.condition)?;
        let names = contract
            .condition
            .names()
            .into_iter()
            .filter_map(|name| self.slots.get(&name).map(|&slot| (name, slot)))
            .collect();
        let index = self.chunk.contracts.len();
        self.chunk.contracts.push(ContractInfo {
            function: function.to_string(),
            ensure: contract.ensure,
            condition: contract.condition.to_string(),
            rule: None,
            whole: None,
            names,
            made: false,
        });
        self.emit(Op::Contract(index), contract.span);
        Ok(())
    }

    /// Whether a call of `name` leaves a value when it doesn't fail.
    fn gives_back(&self, name: &str) -> bool {
        match self.functions.get(name) {
            Some(&index) => match self.chunk.functions.get(index) {
                Some(function) => function.returns,
                // A function that calls itself is still being compiled.
                None => self.fn_returns == Some(true),
            },
            None => match crate::native::find(name) {
                Some((_, native)) => native.result.is_some(),
                None => true,
            },
        }
    }

    /// Pushes the arguments and calls `name`.
    fn call(
        &mut self,
        name: &str,
        name_span: Span,
        args: &[Expr],
        span: Span,
    ) -> Result<(), Diagnostic> {
        if let Some(&index) = self.functions.get(name) {
            for arg in args {
                self.expression(arg)?;
            }
            self.emit(Op::Call(index), span);
            return Ok(());
        }
        if name == crate::parser::ASK || crate::parser::kind_asked(name).is_some() {
            for arg in args {
                self.expression(arg)?;
            }
            let shape = crate::parser::kind_asked(name)
                .map(|kind| crate::json::shape_of(&kind, &self.types));
            let index = self.chunk.asks.len();
            self.chunk.asks.push(shape);
            self.emit(Op::Ask(index), span);
            return Ok(());
        }
        if let Some(kind) = crate::parser::kind_read_as(name) {
            for arg in args {
                self.expression(arg)?;
            }
            let index = self.chunk.shapes.len();
            self.chunk
                .shapes
                .push(crate::json::shape_of(&kind, &self.types));
            self.emit(Op::Read(index), span);
            return Ok(());
        }
        let Some((index, _)) = crate::native::find(name) else {
            return Err(Diagnostic::new(
                name_span,
                format!(
                    "There's no function called {name}.\n\
                     Write fn {name}(...) above the line that calls it."
                ),
            ));
        };
        for arg in args {
            self.expression(arg)?;
        }
        // `query(file, sql)` gives the left-out values as a record with no fields.
        if args.len() + 1 == crate::native::NATIVES[index].params.len()
            && crate::native::last_is_optional(name)
        {
            self.constant(Value::Record(Vec::new()), span);
        }
        self.emit(Op::Native(index), span);
        Ok(())
    }

    /// Compiles lines whose new names end with them: a loop's body, or a case's block.
    fn lines_of_their_own(&mut self, body: &[Statement]) -> Result<(), Diagnostic> {
        let outside = self.slots.clone();
        for statement in body {
            self.statement(statement)?;
        }
        self.slots = outside;
        Ok(())
    }

    /// `for name in list`: the name is the item, and the list is kept as it was.
    fn for_list(
        &mut self,
        name: &str,
        name_span: Span,
        list: &Expr,
        body: &[Statement],
        span: Span,
    ) -> Result<(), Diagnostic> {
        self.expression(list)?;
        let list_slot = self.fresh_slot();
        self.emit(Op::Store(list_slot), list.span);

        let index_slot = self.fresh_slot();
        self.constant(Value::Number(Decimal::from_int(1)), span);
        self.emit(Op::Store(index_slot), span);

        let item_slot = self.fresh_slot();
        let previous = self.slots.insert(name.to_string(), item_slot);

        let loop_start = self.code.len();
        self.emit(Op::Load(index_slot), span);
        self.emit(Op::LengthOf(list_slot), list.span);
        self.emit(Op::Compare(Comparison::Greater), span);
        let to_body = self.emit(Op::JumpIfFalse(0), span);
        let leave = self.emit(Op::Jump(0), span);
        self.patch(to_body);

        self.emit(Op::Load(index_slot), name_span);
        self.emit(Op::ItemOf(list_slot), name_span);
        self.emit(Op::Store(item_slot), name_span);
        self.lines_of_their_own(body)?;
        self.emit(Op::Load(index_slot), span);
        self.constant(Value::Number(Decimal::from_int(1)), span);
        self.emit(Op::Add, span);
        self.emit(Op::Store(index_slot), span);
        let back = self.emit(Op::Jump(0), span);
        if let Some(Op::Jump(to)) = self.code.get_mut(back) {
            *to = loop_start;
        }
        self.patch(leave);

        match previous {
            Some(old) => {
                self.slots.insert(name.to_string(), old);
            }
            None => {
                self.slots.remove(name);
            }
        }
        Ok(())
    }

    /// `students where score >= 50`: walks the list and keeps each record whose condition
    /// is true. The fields the condition reads are names while it is tested.
    fn filter(&mut self, list: &Expr, condition: &Expr, span: Span) -> Result<(), Diagnostic> {
        let reads = self
            .where_reads
            .iter()
            .find(|(where_span, _)| *where_span == span)
            .map(|(_, reads)| reads.clone());
        let (fields, plain) = match reads {
            Some(WhereReads::Fields(fields)) => (fields, false),
            Some(WhereReads::Item) => (Vec::new(), true),
            None => (Vec::new(), false),
        };
        self.expression(list)?;
        let list_slot = self.fresh_slot();
        self.emit(Op::Store(list_slot), list.span);
        self.emit(Op::List(0), span);
        let kept_slot = self.fresh_slot();
        self.emit(Op::Store(kept_slot), span);
        let index_slot = self.fresh_slot();
        self.constant(Value::Number(Decimal::from_int(1)), span);
        self.emit(Op::Store(index_slot), span);
        let item_slot = self.fresh_slot();

        let loop_start = self.code.len();
        self.emit(Op::Load(index_slot), span);
        self.emit(Op::LengthOf(list_slot), list.span);
        self.emit(Op::Compare(Comparison::Greater), span);
        let to_body = self.emit(Op::JumpIfFalse(0), span);
        let leave = self.emit(Op::Jump(0), span);
        self.patch(to_body);

        self.emit(Op::Load(index_slot), span);
        self.emit(Op::ItemOf(list_slot), span);
        self.emit(Op::Store(item_slot), span);
        let mut previous = Vec::new();
        if plain {
            let it = IT.to_string();
            previous.push((it.clone(), self.slots.insert(it, item_slot)));
        }
        for field in &fields {
            let slot = self.fresh_slot();
            self.emit(Op::Load(item_slot), span);
            let name = self.field_name(field);
            self.emit(Op::GetField(name), span);
            self.emit(Op::Store(slot), span);
            previous.push((field.clone(), self.slots.insert(field.clone(), slot)));
        }
        let tested = self.expression(condition);
        for (field, old) in previous.into_iter().rev() {
            match old {
                Some(old) => self.slots.insert(field, old),
                None => self.slots.remove(&field),
            };
        }
        tested?;
        let skip = self.emit(Op::JumpIfFalse(0), condition.span);
        self.emit(Op::Load(item_slot), span);
        self.emit(Op::Append(kept_slot), span);
        self.patch(skip);

        self.emit(Op::Load(index_slot), span);
        self.constant(Value::Number(Decimal::from_int(1)), span);
        self.emit(Op::Add, span);
        self.emit(Op::Store(index_slot), span);
        let back = self.emit(Op::Jump(0), span);
        if let Some(Op::Jump(to)) = self.code.get_mut(back) {
            *to = loop_start;
        }
        self.patch(leave);
        self.emit(Op::Load(kept_slot), span);
        Ok(())
    }

    fn get_step(&mut self, step: &crate::parser::Access) -> Result<(), Diagnostic> {
        match step {
            crate::parser::Access::Field { name, span } => {
                let index = self.field_name(name);
                self.emit(Op::GetField(index), *span);
            }
            crate::parser::Access::At { index, span } => {
                self.expression(index)?;
                self.emit(Op::GetAt, *span);
            }
        }
        Ok(())
    }

    /// The stack holds the container, then the new value. An `at` step also needs its index.
    fn set_step(&mut self, step: &crate::parser::Access) -> Result<(), Diagnostic> {
        match step {
            crate::parser::Access::Field { name, span } => {
                let index = self.field_name(name);
                self.emit(Op::SetField(index), *span);
            }
            crate::parser::Access::At { index, span } => {
                self.expression(index)?;
                self.emit(Op::Swap, *span);
                self.emit(Op::SetAt, *span);
            }
        }
        Ok(())
    }

    fn field_name(&mut self, name: &str) -> usize {
        self.chunk.constants.push(Value::Text(name.to_string()));
        self.chunk.constants.len() - 1
    }

    fn fresh_slot(&mut self) -> usize {
        let slot = self.slot_count;
        self.slot_count += 1;
        slot
    }

    /// The slot of `expr` when it is only a name, so it can be read without a copy.
    fn named_slot(&self, expr: &Expr) -> Option<usize> {
        match &expr.kind {
            ExprKind::Name(name) => self.slots.get(name).copied(),
            ExprKind::Group(inner) => self.named_slot(inner),
            _ => None,
        }
    }

    /// The slot of an existing value.
    fn slot(&self, name: &str, span: Span) -> Result<usize, Diagnostic> {
        // The checker reports unknown names first; this keeps the compiler from
        // panicking if it is ever called on unchecked code.
        self.slots.get(name).copied().ok_or_else(|| {
            Diagnostic::new(
                span,
                format!(
                    "There's no value called {name}.\n\
                     Values must be created with {name} = ... before they can be used."
                ),
            )
        })
    }

    fn constant(&mut self, value: Value, span: Span) {
        self.chunk.constants.push(value);
        let index = self.chunk.constants.len() - 1;
        self.emit(Op::Constant(index), span);
    }

    /// Adds an instruction and returns its index.
    fn emit(&mut self, op: Op, span: Span) -> usize {
        self.code.push(op);
        self.spans.push(span);
        self.code.len() - 1
    }

    /// Points the jump at `index` to the next instruction to be emitted.
    fn patch(&mut self, index: usize) {
        let target = self.code.len();
        match self.code.get_mut(index) {
            Some(Op::Jump(to) | Op::JumpIfFalse(to) | Op::MatchFound(to)) => *to = target,
            Some(Op::OnFail(_, to)) => *to = target,
            _ => {}
        }
    }

    /// `transaction`: begin, run the lines, commit. A failure on the way, or in the
    /// commit, undoes the changes and then runs the `on DatabaseFailed` line.
    fn transaction(
        &mut self,
        target: &Expr,
        body: &[Statement],
        handler: Option<&crate::parser::Handler>,
        span: Span,
    ) -> Result<(), Diagnostic> {
        self.expression(target)?;
        self.transaction_jumps = Some(Vec::new());
        self.emit(Op::Begin, span);
        self.database_failure_check(span);
        for statement in body {
            self.statement(statement)?;
        }
        self.emit(Op::Commit, span);
        self.database_failure_check(span);
        let rollbacks = self.transaction_jumps.take().unwrap_or_default();
        let done = self.emit(Op::Jump(0), span);
        for jump in rollbacks {
            self.patch(jump);
        }
        self.emit(Op::Rollback, span);
        let reason_slot = self.slot_count;
        self.slot_count += 1;
        self.emit(Op::Store(reason_slot), span);
        match handler {
            Some(crate::parser::Handler {
                body: Recovery::Stop(body),
                span: handler_span,
                reason,
                name,
                ..
            }) => {
                self.with_reason(name, reason.as_ref(), reason_slot, |compiler| {
                    compiler.statement(body)
                })?;
                match self.fn_returns {
                    None => {
                        let halt = self.emit(Op::Jump(0), *handler_span);
                        self.halts.push(halt);
                    }
                    Some(false) => {
                        self.emit(Op::Return(false), *handler_span);
                    }
                    Some(true) => {}
                }
            }
            _ => {
                // The checker asks for an `on DatabaseFailed` line, so this is only a
                // failure that carries on to whatever is outside the transaction.
                self.emit(Op::Load(reason_slot), span);
                self.constant(Value::Text(crate::database::FAILED.to_string()), span);
                self.emit(Op::Fail, span);
            }
        }
        self.patch(done);
        Ok(())
    }

    /// Inside a transaction, a failure that the last statement left on the stack jumps
    /// to the rollback. Outside one, nothing is added.
    fn database_failure_check(&mut self, span: Span) {
        if self.transaction_jumps.is_none() {
            return;
        }
        let name = self.chunk.constants.len();
        self.chunk
            .constants
            .push(Value::Text(crate::database::FAILED.to_string()));
        let jump = self.emit(Op::OnFail(name, 0), span);
        if let Some(jumps) = self.transaction_jumps.as_mut() {
            jumps.push(jump);
        }
    }

    /// On failure, run the matching handler and leave, or push its value and carry on.
    /// On success, the value stays.
    fn handlers(
        &mut self,
        handlers: &[crate::parser::Handler],
        span: Span,
    ) -> Result<(), Diagnostic> {
        if handlers.is_empty() {
            return Ok(());
        }
        let mut jumps = Vec::new();
        for handler in handlers {
            let name = self.chunk.constants.len();
            self.chunk.constants.push(Value::Text(handler.name.clone()));
            jumps.push(self.emit(Op::OnFail(name, 0), handler.span));
        }
        let mut carry_on = vec![self.emit(Op::Jump(0), span)];
        for (handler, jump) in handlers.iter().zip(jumps) {
            self.patch(jump);
            // The failure's reason is on the stack, for `on Declined why -> ...`.
            let reason_slot = self.slot_count;
            self.slot_count += 1;
            self.emit(Op::Store(reason_slot), handler.span);
            let body = match &handler.body {
                Recovery::Stop(body) => body,
                Recovery::Value(value) => {
                    self.with_reason(&handler.name, handler.reason.as_ref(), reason_slot, |c| {
                        c.expression(value)
                    })?;
                    carry_on.push(self.emit(Op::Jump(0), handler.span));
                    continue;
                }
            };
            self.with_reason(&handler.name, handler.reason.as_ref(), reason_slot, |c| {
                c.statement(body)
            })?;
            match self.fn_returns {
                None => {
                    let halt = self.emit(Op::Jump(0), handler.span);
                    self.halts.push(halt);
                }
                Some(false) => {
                    self.emit(Op::Return(false), handler.span);
                }
                Some(true) => {}
            }
        }
        for jump in carry_on {
            self.patch(jump);
        }
        Ok(())
    }

    /// Compiles an `on` line's work with its failure's reason in `slot`, named `reason`
    /// when the line names it: `on Declined why -> say why`.
    fn with_reason(
        &mut self,
        failure: &str,
        reason: Option<&(String, Span)>,
        slot: usize,
        work: impl FnOnce(&mut Compiler) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let previous =
            reason.map(|(name, _)| (name.clone(), self.slots.insert(name.clone(), slot)));
        self.caught.push((failure.to_string(), slot));
        let done = work(self);
        self.caught.pop();
        if let Some((name, previous)) = previous {
            match previous {
                Some(old) => {
                    self.slots.insert(name, old);
                }
                None => {
                    self.slots.remove(&name);
                }
            }
        }
        done
    }

    fn open_maybe(
        &mut self,
        subject: &Expr,
        arms: &[crate::parser::Catch],
        span: Span,
    ) -> Result<(), Diagnostic> {
        if arms
            .iter()
            .any(|arm| matches!(arm.case, Case::Choices(_) | Case::Else))
        {
            return self.open_choice(subject, arms, span);
        }
        self.expression(subject)?;
        let missing_at = self.emit(Op::MatchFound(0), span);
        let mut end_jumps = Vec::new();
        if let Some((found, name, name_span)) = arms.iter().find_map(|arm| match &arm.case {
            Case::Found(name, name_span) => Some((arm, name.clone(), *name_span)),
            _ => None,
        }) {
            let slot = self.slot_count;
            self.slot_count += 1;
            let previous = self.slots.insert(name.clone(), slot);
            self.emit(Op::Store(slot), name_span);
            self.statement(&found.body)?;
            match previous {
                Some(old) => {
                    self.slots.insert(name, old);
                }
                None => {
                    self.slots.remove(&name);
                }
            }
            end_jumps.push(self.emit(Op::Jump(0), span));
        }
        self.patch(missing_at);
        if let Some(missing) = arms.iter().find(|arm| arm.case == Case::Missing) {
            self.statement(&missing.body)?;
        }
        for jump in end_jumps {
            self.patch(jump);
        }
        Ok(())
    }

    /// `when order.status`, then `paid -> ...`, `pending, refunded -> ...`, `else -> ...`.
    /// The choice is text, compared with each name in turn.
    fn open_choice(
        &mut self,
        subject: &Expr,
        arms: &[crate::parser::Catch],
        span: Span,
    ) -> Result<(), Diagnostic> {
        self.expression(subject)?;
        let slot = self.slot_count;
        self.slot_count += 1;
        self.emit(Op::Store(slot), span);
        let mut end_jumps = Vec::new();
        for arm in arms {
            let names = match &arm.case {
                Case::Choices(names) => names,
                _ => continue,
            };
            let mut to_body = Vec::new();
            for (name, name_span) in names {
                self.emit(Op::Load(slot), *name_span);
                self.constant(Value::Text(name.clone()), *name_span);
                self.emit(Op::Compare(Comparison::Equal), *name_span);
                let next = self.emit(Op::JumpIfFalse(0), *name_span);
                to_body.push(self.emit(Op::Jump(0), *name_span));
                self.patch(next);
            }
            let skip = self.emit(Op::Jump(0), arm.span);
            for jump in to_body {
                self.patch(jump);
            }
            self.statement(&arm.body)?;
            end_jumps.push(self.emit(Op::Jump(0), arm.span));
            self.patch(skip);
        }
        if let Some(otherwise) = arms.iter().find(|arm| arm.case == Case::Else) {
            self.statement(&otherwise.body)?;
        }
        for jump in end_jumps {
            self.patch(jump);
        }
        Ok(())
    }

    fn try_call(&mut self, inner: &Expr) -> Result<(), Diagnostic> {
        let crate::parser::ExprKind::Call {
            name,
            name_span,
            args,
        } = &inner.kind
        else {
            self.expression(inner)?;
            return Ok(());
        };
        self.call(name, *name_span, args, inner.span)?;
        let mut fails = self.fails_of(name);
        // `try query(...) as list of Booking` passes on the query's failures too.
        if crate::parser::kind_read_as(name).is_some() {
            if let Some(crate::parser::Expr {
                kind: crate::parser::ExprKind::Call { name: read, .. },
                ..
            }) = args.first()
            {
                let mut inner = self.fails_of(read);
                inner.retain(|failure| !fails.contains(failure));
                inner.append(&mut fails);
                fails = inner;
            }
        }
        let mut jumps = Vec::new();
        for failure in &fails {
            let name_index = self.chunk.constants.len();
            self.chunk.constants.push(Value::Text(failure.clone()));
            jumps.push(self.emit(Op::OnFail(name_index, 0), inner.span));
        }
        let success = self.emit(Op::Jump(0), inner.span);
        for (failure, jump) in fails.iter().zip(jumps) {
            self.patch(jump);
            self.constant(Value::Text(failure.clone()), inner.span);
            self.emit(Op::Fail, inner.span);
        }
        self.patch(success);
        Ok(())
    }

    /// The failures a call of `name` can leave with.
    fn fails_of(&self, name: &str) -> Vec<String> {
        match self.failures.get(name) {
            Some(fails) => fails.clone(),
            None if crate::parser::kind_read_as(name).is_some() => vec!["Invalid".to_string()],
            None if crate::parser::kind_asked(name).is_some() => {
                vec!["ModelFailed".to_string(), "Invalid".to_string()]
            }
            None if name == crate::parser::ASK => vec!["ModelFailed".to_string()],
            None => crate::native::find(name)
                .map(|(_, native)| native.fails.iter().map(|fail| fail.to_string()).collect())
                .unwrap_or_default(),
        }
    }
}

/// A number literal that doesn't fit in a Quill number.
pub fn too_many_digits(number: &str, span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        format!(
            "{number} has more digits than a Quill number can hold.\n\
             Numbers can have up to 38 digits in total, before and after the point."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn compile_source(source: &str) -> Result<Chunk, Diagnostic> {
        compile(&parse(&lex(source).unwrap()).unwrap())
    }

    fn number(written: &str) -> Value {
        Value::Number(Decimal::parse(written).unwrap())
    }

    #[test]
    fn compiles_values_and_say() {
        let chunk = compile_source("greeting = \"Hi\"\nsay greeting\nsay 7").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::Store(0),
                Op::Load(0),
                Op::Say,
                Op::Constant(1),
                Op::Say,
            ]
        );
        assert_eq!(
            chunk.constants,
            vec![Value::Text("Hi".to_string()), number("7")]
        );
        assert_eq!(chunk.slot_count, 1);
        assert_eq!(chunk.spans.len(), chunk.code.len());
    }

    #[test]
    fn each_value_gets_its_own_slot() {
        let chunk = compile_source("a = 1\nb = a\nsay b").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::Store(0),
                Op::Load(0),
                Op::Store(1),
                Op::Load(1),
                Op::Say,
            ]
        );
        assert_eq!(chunk.slot_count, 2);
    }

    #[test]
    fn set_stores_into_the_existing_slot() {
        let chunk = compile_source("var n = 1\nset n = n + 1").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::Store(0),
                Op::Load(0),
                Op::Constant(1),
                Op::Add,
                Op::Store(0),
            ]
        );
        assert_eq!(chunk.slot_count, 1);
    }

    #[test]
    fn compiles_a_check_and_an_example() {
        let chunk = compile_source("check \"Hi\" == \"Hi\"\n--- example: 1 < 2").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::Constant(1),
                Op::Check {
                    op: Comparison::Equal,
                    example: false
                },
                Op::Constant(2),
                Op::Constant(3),
                Op::Check {
                    op: Comparison::Less,
                    example: true
                },
            ]
        );
    }

    #[test]
    fn calculations_follow_the_order_of_operations() {
        let chunk = compile_source("say 1 + 2 * -3").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::Constant(1),
                Op::Constant(2),
                Op::Negate,
                Op::Multiply,
                Op::Add,
                Op::Say,
            ]
        );
    }

    #[test]
    fn values_inside_text_are_joined() {
        let chunk = compile_source("n = 1\nsay \"n is {n}!\"").unwrap();
        assert_eq!(
            &chunk.code[2..],
            &[
                Op::Constant(1),
                Op::Load(0),
                Op::Constant(2),
                Op::Join(3),
                Op::Say,
            ]
        );
    }

    #[test]
    fn a_for_loop_counts_until_the_number_passes_the_end() {
        let chunk = compile_source("for i in 1..2\n  say i").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::Store(0),
                Op::Constant(1),
                Op::Store(1),
                Op::Load(0),
                Op::Load(1),
                Op::Compare(Comparison::Greater),
                Op::JumpIfFalse(9),
                Op::Jump(16),
                Op::Load(0),
                Op::Say,
                Op::Load(0),
                Op::Constant(2),
                Op::Add,
                Op::Store(0),
                Op::Jump(4),
            ]
        );
    }

    #[test]
    fn when_jumps_past_the_other_cases() {
        let chunk = compile_source("when\n  true -> say 1\n  else -> say 2").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::JumpIfFalse(5),
                Op::Constant(1),
                Op::Say,
                Op::Jump(7),
                Op::Constant(2),
                Op::Say,
            ]
        );
    }

    #[test]
    fn and_and_or_stop_early() {
        let chunk = compile_source("say false and true").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::JumpIfFalse(4),
                Op::Constant(1),
                Op::Jump(5),
                Op::Constant(2),
                Op::Say,
            ]
        );
        let chunk = compile_source("say true or false").unwrap();
        assert_eq!(
            chunk.code,
            vec![
                Op::Constant(0),
                Op::JumpIfFalse(4),
                Op::Constant(1),
                Op::Jump(5),
                Op::Constant(2),
                Op::Say,
            ]
        );
    }

    #[test]
    fn unchecked_unknown_name_is_an_error_not_a_panic() {
        let err = compile_source("say ghost").unwrap_err();
        assert_eq!((err.line, err.column), (1, 5));
        let err = compile_source("set ghost = 1").unwrap_err();
        assert_eq!((err.line, err.column), (1, 5));
    }
}
