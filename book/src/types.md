# Types

A booking always has a venue, a number of guests, and a fee. A `record` can hold those, but nothing stops one booking from forgetting its fee, or another from having 9000 guests in a hall for 500. A `type` writes down, once, what every booking has and what each field allows.

```quill
type Booking
  venue: text
  guests: number where 1..500
  fee: USD

hall = Booking venue = "Town Hall", guests = 120, fee = 500 USD
say hall.venue
say hall.guests
```

```output
Town Hall
120
```

`type Booking` names a kind of record. Each line under it is one field: a name, then `:`, then its kind, the same way a function writes a parameter. A field can have a range with `where`, as in [Contracts](contracts.md#a-range-on-a-parameter-where).

`Booking venue = ..., guests = ..., fee = ...` makes a new booking. It reads like `record`, with the type's name in place of the word `record`. A type's name starts with a capital letter, so it stands apart from values.

## Making a record of a type

Every field has to be there, and each one has to be the right kind. A long record can put one field on each line:

```quill
type Booking
  venue: text
  guests: number where 1..500
  fee: USD

garden = Booking
  venue = "Garden"
  guests = 40
  fee = 200 USD

say garden
```

```output
venue: Garden
guests: 40
fee: 200 USD
```

A field that might not have a value is a `maybe`, and you write `missing` or `found` for it, as in [Maybe](maybe.md):

```quill
type Guest
  name: text
  phone: maybe text

amina = Guest name = "Amina", phone = found "555-0101"
omar = Guest name = "Omar", phone = missing
say omar.name
```

```output
Omar
```

## Types in functions

A function can take a type, and give one back. Write the type's name where a kind goes:

```quill
type Booking
  venue: text
  guests: number where 1..500
  fee: USD

fn deposit(b: Booking) -> USD
  return b.fee / 5

fn bigger(b: Booking, more: number) -> Booking
  return Booking venue = b.venue, guests = b.guests + more, fee = b.fee

hall = Booking venue = "Town Hall", guests = 120, fee = 500 USD
say deposit(hall)
say bigger(hall, 30).guests
```

```output
100 USD
150
```

A list of a type is written `list of Booking`. Everything in [Asking for data](asking.md) works on it:

```quill
type Booking
  venue: text
  guests: number where 1..500
  fee: USD

hall = Booking venue = "Town Hall", guests = 120, fee = 500 USD
garden = Booking venue = "Garden", guests = 40, fee = 200 USD
bookings = list hall, garden

say get venue of bookings where guests > 100
say sum fee of bookings
```

```output
Town Hall
700 USD
```

## The rules always hold

A field's `where` is checked every time a record of the type is made. When the value is written right there, Quill finds the mistake before the program runs:

```quill,error,file=hall.quill
type Booking
  venue: text
  guests: number where 1..500

big = Booking venue = "Stadium", guests = 9000
```

```output
Problem on line 5 of hall.quill:

    big = Booking venue = "Stadium", guests = 9000
                                              ^^^^
A Booking takes guests from 1 through 500, but this one gives 9000.
Line 3 says guests where 1..500.
```

A calculation, or a name whose value is written in the code and never changes, is found before the program runs too:

```quill,error,file=hall.quill
type Booking
  venue: text
  guests: number where 1..500

crowd = 400 + 200
big = Booking venue = "Stadium", guests = crowd
```

```output
Problem on line 6 of hall.quill:

    big = Booking venue = "Stadium", guests = crowd
          ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
A Booking takes guests from 1 through 500, but guests is 600.
A Booking can't be made with a value outside that range. Check the value before making the Booking.
Quill found this by trying that record before running the program.
```

When the value is only known while the program runs, making the record stops the program. Here it comes from a function:

```quill,error,file=hall.quill
type Booking
  venue: text
  guests: number where 1..500

fn count_tickets() -> number
  return 600

say "Counting"
big = Booking venue = "Stadium", guests = count_tickets()
```

```output
Counting
Problem on line 9 of hall.quill:

    big = Booking venue = "Stadium", guests = count_tickets()
          ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
A Booking takes guests from 1 through 500, but guests is 600.
A Booking can't be made with a value outside that range. Check the value before making the Booking.
```

A function that takes a `Booking` checks the rules too, so even a plain `record` with the same fields can't bring a value outside the range into it. Inside the function, `b.guests` is always from 1 through 500.

### Whole numbers

`guests: number where 1..500` takes 120, but it takes 120.5 too, because that is a number from 1 through 500. When a field counts something, write `whole number`. It can have a range as well:

```quill,error,file=hall.quill
type Booking
  venue: text
  guests: whole number where 1..500

half = Booking venue = "Town Hall", guests = 120.5
```

```output
Problem on line 5 of hall.quill:

    half = Booking venue = "Town Hall", guests = 120.5
                                                 ^^^^^
A Booking takes guests as a whole number, but 120.5 isn't whole.
Line 3 says guests: whole number. Write a number with nothing after the point.
```

It is checked in the same places as a range: when a record is made, when a function takes one, and when [JSON](json.md) or a [database](database.md) row is read `as Booking`. See [Whole numbers](functions.md#whole-numbers).

## Choices: one of a few values

Some values can only be one of a few things. An order is pending, paid or refunded, and nothing else. Text like `"paid"` would let a typo like `"payd"` slip through, so Quill has **choices**. Write `type`, the name, `is one of`, and the choices:

```quill
type Status is one of pending, paid, refunded

status = Status.paid
say status
```

```output
paid
```

- A choice is written with its type's name and a dot: `Status.paid`. Quill checks the name, so `Status.payd` is a mistake found before the program runs.
- The choices are written in small letters, and each one once.
- A choice is its own kind. It can be a field of a type, a parameter, or what a function gives back, and `==` and `!=` compare two of the same type.

A choice is most useful in a field:

```quill
type Status is one of pending, paid, refunded

type Order
  id: number
  status: Status

orders = list (Order id = 1, status = Status.paid), (Order id = 2, status = Status.pending)
say count of orders where status == Status.pending
```

```output
1
```

### A case for every choice

`when`, then a choice, then a case for each choice under it. This is where choices help most: Quill makes sure none is forgotten.

```quill
type Status is one of pending, paid, refunded

fn label(status: Status) -> text
  when status
    pending -> return "waiting for payment"
    paid -> return "thank you"
    refunded -> return "money sent back"

say label(Status.paid)
say label(Status.refunded)
```

```output
thank you
money sent back
```

Several choices can share one case, with commas: `paid, refunded -> return "done"`. `else` at the end handles every choice not named above it.

Leave a choice out, and Quill says which one. When you add a choice to a type later, every `when` that forgot it is pointed out, so no part of the program quietly does the wrong thing:

```quill,error
type Status is one of pending, paid, refunded

fn label(status: Status) -> text
  when status
    pending -> return "waiting for payment"
    paid -> return "thank you"
```

```output
Problem on line 4 of example.quill:

      when status
      ^^^^
This when doesn't handle the choice refunded of Status.
A when on a Status handles every choice, so none is forgotten. Add a case for it, or end with else.

Did you mean:  refunded -> say "..."
```

When each case only chooses a value, put the `when` where the value goes, and give a value after each `->`. The same rule holds: every choice is handled, or the last case is `else`.

```quill
type Status is one of pending, paid, refunded

fn label(status: Status) -> text
  return when status
    pending -> "waiting for payment"
    paid, refunded -> "done"

say label(Status.pending)
say label(Status.refunded)
```

```output
waiting for payment
done
```

### Choices in JSON and databases

In JSON and in a database, a choice is its name as text: `json(order)` writes `"status":"paid"`. Reading it back with `as` checks the name, so text that isn't one of the choices is `Invalid`:

```quill
type Status is one of pending, paid, refunded

type Order
  id: number
  status: Status

text = """\{"id": 7, "status": "lost"\}"""
order = text as Order
  on Invalid -> say "That order has a status Quill doesn't know."
```

```output
That order has a status Quill doesn't know.
```

A choice on its own can be read from its plain name, without JSON's quotes. That is how it arrives from a query parameter like `?status=paid`, or from a form field:

```quill
type Status is one of pending, paid, refunded

fn status_from(written: text) -> text
  status = written as Status
    on Invalid -> return "{written} isn't a status."
  return "Showing the {status} orders."

say status_from("paid")
say status_from("lost")
```

```output
Showing the paid orders.
lost isn't a status.
```

When `ask` reads a model's answer `as` a type with a choice, the model is told the choices, too.

### Common mistakes with choices

A choice is not text, so it isn't compared with text:

```quill,error
type Status is one of pending, paid, refunded

status = Status.paid
say status == "paid"
```

```output
Problem on line 4 of example.quill:

    say status == "paid"
        ^^^^^^^^^^^^^^^^
This compares a Status (status) to Text ("paid").
Both sides have to be the same kind of value, and Quill won't turn one into the other.

Did you mean:  say status == Status.paid
```

Under `when`, a case names the choice alone, because `when` already knows the type. Write `paid ->`, not `Status.paid ->`.

## Common mistakes

Every field has to be there:

```quill,error
type Booking
  venue: text
  guests: number

hall = Booking venue = "Town Hall"
```

```output
Problem on line 5 of example.quill:

    hall = Booking venue = "Town Hall"
           ^^^^^^^
This Booking is missing the field guests.
Every Booking has all of its fields. Add it, or use missing for a maybe field.
```

A misspelled field is found before the program runs:

```quill,error
type Booking
  venue: text
  guests: number

hall = Booking venue = "Town Hall", gests = 120
```

```output
Problem on line 5 of example.quill:

    hall = Booking venue = "Town Hall", gests = 120
                                        ^^^^^
A Booking has no field called gests.
Its fields are venue, guests.

Did you mean:  guests
```

A type can't hold itself, because that one would hold another, and so on forever. Hold something that names the other one, like its id:

```quill,error
type Person
  name: text
  manager: maybe Person
```

```output
Problem on line 3 of example.quill:

      manager: maybe Person
               ^^^^^^^^^^^^
A Person can't hold a Person inside it, because that one would hold another, forever.
Hold something that names the other Person instead, like its id.
```

`quill explain` shows what a type line means. On `type Booking`, it lists each field and when its range is checked.

## Try it

1. Write `type Student` with `name: text` and `score: whole number where 0..100`. Make two students and `say` each one.
2. Make a student with a score of `120`, then one with `80.5`, and read what Quill says.
3. Write `fn passed(s: Student) -> true/false` that gives back whether the score is 50 or more.
4. Put your students in a list, and `say get name of students where score >= 50`.
5. Write `type Size is one of small, medium, large`, and a function that gives back a price for each size with `when`. Take one case away and read what Quill says.
