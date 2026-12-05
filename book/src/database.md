# Saving Data in a Database

A program forgets everything when it stops. A [web service](web.md) that takes bookings has to remember them after a restart, and find them again quickly: the unpaid ones, the ones for Friday, the one with this id. That's what a database is for.

Quill has one built in: **SQLite**, which keeps a whole database in one file next to your program. There's nothing to install and no server to run. The `db` module gives you two functions:

- `query(file, sql, values)` reads rows.
- `change(file, sql, values)` adds, changes or removes rows, and makes tables.

You talk to the database in **SQL**, the language almost every database understands. This chapter shows the few SQL statements you need.

## A first database

```quill
bring db
permit read "data"
permit write "data"

made = change("data/shop.db", "create table bookings (name text, guests integer)")
  on DatabaseFailed -> say "The database can't be opened."
added = change("data/shop.db", "insert into bookings (name, guests) values ('Amina', 120)")
  on DatabaseFailed -> say "The booking wasn't saved."
say "Saved {added} booking."

rows = query("data/shop.db", "select name, guests from bookings")
  on DatabaseFailed -> say "The bookings can't be read."
say rows
```

```output
Saved 1 booking.
[{"name":"Amina","guests":120}]
```

Each part has a job:

- `bring db` brings in Quill's database module, so a reader sees at the top that the program keeps data.
- The database is a file, so it needs [permits](permits.md) like any file. `query` reads, so it needs `permit read`. `change` writes, so it needs `permit write`. The first `change` makes the file, and the `data` folder, when they don't exist yet.
- `create table bookings (name text, guests integer)` makes a table called `bookings`. Each row has a `name`, which is text, and `guests`, a whole number.
- `insert into ... values (...)` adds a row. `change` gives back how many rows it changed: here, 1.
- `select name, guests from bookings` reads those columns of every row. `query` gives them back as JSON text: a list with one record for each row.

## Reading rows as a type

JSON text isn't much use on its own. Read it with `as`, just like a web request's body (see [JSON](json.md)), and every row is checked against your type:

```quill
bring db
permit read "data"
permit write "data"

type Booking
  name: text
  guests: number where 1..500

made = change("data/shop.db", "create table bookings (name text, guests integer)")
  on DatabaseFailed -> say "The database can't be opened."
added = change("data/shop.db", "insert into bookings values ('Amina', 120), ('Bo', 40)")
  on DatabaseFailed -> say "The bookings weren't saved."

bookings = query("data/shop.db", "select name, guests from bookings") as list of Booking
  on DatabaseFailed -> say "The bookings can't be read."
  on Invalid -> say "A booking in the database doesn't fit the type."
for booking in bookings
  say "{booking.name}: {booking.guests} guests"
say "{sum guests of bookings} guests in all"
```

```output
Amina: 120 guests
Bo: 40 guests
160 guests in all
```

From here on, `bookings` is an ordinary list of `Booking`, so `where`, `sum`, `sorted by` and `for` all work on it. If a row doesn't fit the type (a missing column, text where a number belongs, `guests` of 9000), you get `Invalid` instead of a wrong value.

## Putting values into SQL: `:name`

A booking usually comes from a person, through a web request. **Never paste it into the SQL text.** Someone could send a name like `'); delete from bookings; --` and your SQL would do what *they* wrote. This is called SQL injection, and it is one of the most common ways real systems are broken into.

Instead, write `:name` in the SQL where the value goes, and give `change` or `query` a record with a field called `name`:

```quill
bring db
permit read "data"
permit write "data"

type Booking
  name: text
  fee: USD
  paid: true/false

made = change("data/shop.db", "create table bookings (id integer primary key, name text, fee text, paid boolean)")
  on DatabaseFailed -> say "The database can't be opened."

amina = Booking name = "Amina", fee = 1500.50 USD, paid = false
added = change("data/shop.db", "insert into bookings (name, fee, paid) values (:name, :fee, :paid)", amina)
  on DatabaseFailed -> say "Amina wasn't saved."
bo = Booking name = "Bo", fee = 300 USD, paid = true
more = change("data/shop.db", "insert into bookings (name, fee, paid) values (:name, :fee, :paid)", bo)
  on DatabaseFailed -> say "Bo wasn't saved."

unpaid = query("data/shop.db", "select name, fee, paid from bookings where paid = :paid", record paid = false) as list of Booking
  on DatabaseFailed -> say "The bookings can't be read."
  on Invalid -> say "A booking doesn't fit the type."
for booking in unpaid
  say "{booking.name} still owes {booking.fee}"
```

```output
Amina still owes 1500.50 USD
```

Quill fills each `:name` with the field of the same name, and the value never becomes part of the SQL. A whole `Booking` can be passed to an insert: fields the SQL doesn't use are left alone. When the SQL has no `:name` at all, leave the values out, as in the first examples.

## How values are saved

| Quill value | Saved as | Column to declare |
|---|---|---|
| text | text | `text` |
| a whole number | an integer | `integer` |
| a number with a part after the point | exact text, like `"0.10"` | `text` |
| money | exact text, like `"1500.50"` | `text` |
| `true` or `false` | `1` or `0` | `boolean` |
| `missing` | `null` | any |

Money and numbers like `0.10` are saved as text so that not a single digit changes on the way in or out. `as` reads them back exactly. Declare true/false columns `boolean`, so they come back as `true` and `false`.

A list or a record can't go in one column. Save each part in its own column, or save `json(value)` as text.

## When something goes wrong

Quill keeps two kinds of trouble apart, as it does for [web requests](http.md):

- **A mistake in your program** stops it, with what SQLite said: a misspelled table or column, a `:name` with no field in the values, SQL that changes data given to `query`, or two statements in one call. These are bugs to fix, not situations to handle.
- **Trouble a correct program can meet** is the failure `DatabaseFailed`: the file can't be opened or doesn't exist yet when reading, another program holds it locked for more than 5 seconds, or a row breaks a rule of the table, such as a second row with the same `primary key` or `unique` value. Handle it with `on DatabaseFailed`, or pass it on with `try`.

```quill,error
bring db
permit read "data"
permit write "data"

made = change("data/shop.db", "create table bookings (name text)")
  on DatabaseFailed -> say "The database can't be opened."
rows = query("data/shop.db", "select * from bookingz")
  on DatabaseFailed -> say "The bookings can't be read."
```

```output
Problem on line 7 of example.quill:

    rows = query("data/shop.db", "select * from bookingz")
           ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
SQLite couldn't run this SQL: no such table: bookingz.
The SQL was: select * from bookingz
Check the spelling of the table and its columns, and that the table was made with create table first.
```

The misspelled `bookingz` is a bug, so `on DatabaseFailed` doesn't catch it: the program stops and names it. Had the file not existed at all, that would have been `DatabaseFailed`, because a correct program meets that on its first run.

## Putting it in functions

A real program keeps its SQL in a few small functions, each with `fails DatabaseFailed`, so the rest of the program reads like the business it runs:

```quill
bring db
permit read "data"
permit write "data"

type Booking
  name: text
  fee: USD
  paid: true/false

fn setup()
  fails DatabaseFailed
  made = try change("data/shop.db", "create table if not exists bookings (id integer primary key, name text, fee text, paid boolean)")

fn save(booking: Booking)
  fails DatabaseFailed
  added = try change("data/shop.db", "insert into bookings (name, fee, paid) values (:name, :fee, :paid)", booking)

fn mark_paid(name: text) -> number
  fails DatabaseFailed
  return try change("data/shop.db", "update bookings set paid = 1 where name = :name", record name = name)

fn all_bookings() -> list of Booking
  fails DatabaseFailed, Invalid
  return try query("data/shop.db", "select name, fee, paid from bookings order by id") as list of Booking

setup()
  on DatabaseFailed -> say "The database can't be opened."
amina = Booking name = "Amina", fee = 1500.50 USD, paid = false
save(amina)
  on DatabaseFailed -> say "Amina wasn't saved."
bo = Booking name = "Bo", fee = 300 USD, paid = false
save(bo)
  on DatabaseFailed -> say "Bo wasn't saved."
changed = mark_paid("Bo")
  on DatabaseFailed -> 0

bookings = all_bookings()
  on DatabaseFailed -> say "The bookings can't be read."
  on Invalid -> say "A booking doesn't fit the type."
say "Marked {changed} paid."
say "Still owed: {sum fee of bookings where paid == false}"
```

```output
Marked 1 paid.
Still owed: 1500.50 USD
```

`create table if not exists` makes the table the first time and does nothing after that, so `setup()` is safe to run every time the program starts. A function can't see names made outside it, so each one writes the file name. That also lets Quill check the permit before the program runs.

## Common mistakes

- **Forgetting `bring db`.** Quill says `query is part of Quill's db module, which this program doesn't bring` and suggests the line.
- **Forgetting a permit.** `query` needs `permit read`, and `change` needs `permit write`. A program that does both needs both.
- **Pasting values into SQL**, like `"... where name = '{name}'"`. Write `:name` and pass `record name = name`.
- **Using `?` in the SQL.** Other languages write `?` for a value; Quill fills values by name, so write `:id`.
- **Declaring money `real`.** A `real` column turns `0.10` into a binary fraction that isn't exactly 0.10. Declare money `text`.
- **Reading a column that isn't in the type**, or leaving out one that is. `select *` hands `as` every column. Columns the type doesn't name are ignored, but a missing one is `Invalid`.

## Try it

1. Make a table `guests` with a `name` and an `age`. Add three guests, then read them back as a type and say each name.
2. Read only the guests older than 30, with `where age > :age` and `record age = 30`.
3. Add `unique` to the `name` column, add the same guest twice, and handle the second `DatabaseFailed` with a message.
4. Write a `fn remove(name: text) -> number` that runs `delete from guests where name = :name` and gives back how many rows went.
5. Put a database behind the [web service](web.md) from the last chapter: `route POST "/bookings"` saves a booking, and `route GET "/bookings"` reads them all.
