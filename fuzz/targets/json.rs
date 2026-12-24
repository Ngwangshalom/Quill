//! Any text read as a Quill kind. What is accepted must survive being written and read.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quill::json::{read, write, FieldShape, Shape};

fn field(name: &str, shape: Shape) -> FieldShape {
    FieldShape {
        name: name.to_string(),
        shape,
        range: None,
    }
}

fn shapes() -> Vec<Shape> {
    let maybe = |shape| Shape::Maybe(Box::new(shape));
    let record = Shape::Record(vec![
        field("name", Shape::Text),
        FieldShape {
            range: Some((
                quill::decimal::Decimal::from_int(1),
                quill::decimal::Decimal::from_int(500),
            )),
            ..field("guests", Shape::Whole)
        },
        field("fee", Shape::Money("USD".to_string())),
        field("day", maybe(Shape::Date)),
        field("at", maybe(Shape::Time)),
        field("ok", Shape::Bool),
        field("state", Shape::Choice(vec!["Open".into(), "Closed".into()])),
        field("notes", Shape::List(Box::new(Shape::Text))),
    ]);
    vec![
        Shape::Text,
        Shape::Number,
        Shape::Whole,
        Shape::Bool,
        Shape::Money("XAF".to_string()),
        Shape::Date,
        Shape::Time,
        Shape::Choice(vec!["Open".into(), "Closed".into()]),
        maybe(Shape::Number),
        maybe(Shape::Date),
        Shape::List(Box::new(Shape::Number)),
        Shape::List(Box::new(record.clone())),
        record,
    ]
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    for shape in shapes() {
        match read(text, &shape) {
            Ok(value) => {
                let written = write(&value);
                serde_json::from_str::<serde_json::Value>(&written)
                    .unwrap_or_else(|err| panic!("wrote text that isn't JSON: {written} ({err})"));
                let again = read(&written, &shape)
                    .unwrap_or_else(|why| panic!("{shape:?}: {written} can't be read back: {why}"));
                // A time is written in whole seconds and without the name of its zone, so
                // only what comes back from that has to stay the same from then on.
                if format!("{shape:?}").contains("Time") {
                    let third = read(&write(&again), &shape);
                    assert!(third.as_ref() == Ok(&again), "{again:?} became {third:?}");
                } else {
                    assert!(again == value, "{value:?} came back as {again:?}");
                }
                let _ = (value.to_string(), value.written());
            }
            Err(why) => assert!(!why.is_empty()),
        }
    }
});
