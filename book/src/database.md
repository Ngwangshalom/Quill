# Saving Data in a Database

A program forgets everything when it stops. A [web service](web.md) that takes bookings has to remember them after a restart, and find them again quickly: the unpaid ones, the ones for Friday, the one with this id. That's what a database is for.

The `db` module gives you two functions that work the same way for a file or a shared server:

- `query(target, sql, values)` reads rows.
- `change(target, sql, values)` adds, changes or removes rows, and makes tables.

The first argument is where the data lives:

- A **file path** uses **SQLite**, built into Quill: one file next to your program, nothing to install.
- A **`postgres://` or `postgresql://` URL** uses **PostgreSQL**, so several services can share one database.

You talk to the database in **SQL**, the language almost every database understands. This chapter shows the few SQL statements you need, first with SQLite, then with PostgreSQL.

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
- Here the database is a SQLite file, so it needs [permits](permits.md) like any file. `query` reads, so it needs `permit read`. `change` writes, so it needs `permit write`. The first `change` makes the file, and the `data` folder, when they don't exist yet. For a shared server, see [PostgreSQL](#postgresql).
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

## Several changes that stand together

A transfer takes money from one row and adds it to another. If the program stops between the two changes, the money is lost. A `transaction` keeps them together: every change inside it is kept when the block ends, or every change is undone if one of them fails.

```quill
bring db
permit read "data"
permit write "data"

made = change("data/shop.db", "create table if not exists accounts (id integer primary key, name text, balance integer check (balance >= 0))")
  on DatabaseFailed -> say "The database can't be opened."
amina = change("data/shop.db", "insert or ignore into accounts (id, name, balance) values (1, 'Amina', 100)")
  on DatabaseFailed -> say "Amina's account wasn't made."
omar = change("data/shop.db", "insert or ignore into accounts (id, name, balance) values (2, 'Omar', 20)")
  on DatabaseFailed -> say "Omar's account wasn't made."

transaction "data/shop.db"
  taken = change("data/shop.db", "update accounts set balance = balance - :amount where id = 1", record amount = 50)
  given = change("data/shop.db", "update accounts set balance = balance + :amount where id = 2", record amount = 50)
on DatabaseFailed -> say "Nothing moved."
say "Moved 50."

rows = query("data/shop.db", "select name, balance from accounts order by id")
  on DatabaseFailed -> say "The accounts can't be read."
say rows

transaction "data/shop.db"
  taken = change("data/shop.db", "update accounts set balance = balance - :amount where id = 1", record amount = 500)
  given = change("data/shop.db", "update accounts set balance = balance + :amount where id = 2", record amount = 500)
on DatabaseFailed -> say "Nothing moved."
```

```output
Moved 50.
[{"name":"Amina","balance":50},{"name":"Omar","balance":70}]
Nothing moved.
```

Here's how it reads:

- The `transaction` line names the database. Each change inside it names the same one, and Quill checks that before the program runs.
- The changes sit on the lines below it, indented. They run in order, on one connection.
- When the last line finishes, the changes are kept. Nothing else is needed.
- The second transfer takes 500 from Amina's 50. The `check` on `balance` refuses that row, which is a failure. The database undoes the first change too, so Omar's balance is not touched by a half-finished transfer.
- The `on DatabaseFailed` line goes at the same column as `transaction`, after the block. It runs when the transfer was undone. As with any failed call at the top of a program, the program stops after that line.

A change inside a transaction can be part of a calculation. `change` gives back how many rows it changed, so a loop can count them as it goes:

```quill,ignore
var saved = 0
transaction "data/shop.db"
  for line in lines
    set saved = saved + change("data/shop.db", "insert into lines (item, price) values (:item, :price)", line)
on DatabaseFailed -> say "Nothing was saved."
```

If one insert fails, it fails at once: the calculation stops there, every change in the block is undone, and the `on DatabaseFailed` line runs.

A transaction works on one database, and it can't stop early. A `return`, `respond` or `fail` inside it is a mistake, because the changes wouldn't be kept or undone yet. Write it after the block, once you know the answer:

```quill,error
bring db
permit write "data"

fn move(amount: number) -> number
  transaction "data/shop.db"
    taken = change("data/shop.db", "update accounts set balance = balance - :amount where id = 1", record amount = amount)
    return taken
  on DatabaseFailed -> return 0
  return 1
```

```output
Problem on line 7 of example.quill:

        return taken
        ^^^^^^
return would leave the transaction before its changes are kept.
A transaction ends when its last line does. Write the return after it.
```

## PostgreSQL

When more than one program, or more than one machine, needs the same rows, put the data on a PostgreSQL server and pass its URL to the same `query` and `change` words. The SQL, `:name` binding, money-as-text, and `DatabaseFailed` rules stay the same. Only the first argument and the permits change:

```quill,ignore
bring db
permit env "DATABASE_URL"
permit net "db.example.com"

type Account
  email: text

fn accounts_for(url: text, form: Account) -> list of Account
  fails DatabaseFailed, Invalid
  return try query(url, "select email from accounts where email = :email", form) as list of Account

when env("DATABASE_URL")
  found url ->
    rows = accounts_for(url, form)
      on DatabaseFailed -> respond 503, "Try again in a moment."
      on Invalid -> respond 500, "A row isn't an Account."
    respond 200, rows
  missing -> respond 503, "DATABASE_URL isn't set."
```

- A URL must start with `postgres://` or `postgresql://`. Anything else is still a SQLite file path.
- The host in that URL needs `permit net`, like a web request. When the URL comes from `env`, that setting needs `permit env` too.
- You can also write the URL in the call: `query("postgres://…", …)`. Quill then checks `permit net` for that host before the program runs.
- For a local server without TLS, put `sslmode=disable` in the URL (for example `postgres://quill@127.0.0.1:5432/quill?sslmode=disable`).

Connecting to a server takes much longer than a small query, so Quill keeps connections open and uses them again. You don't have to do anything for it. At most 20 are open to one database at a time. When all of them are busy, a call waits up to 5 seconds for one, and then fails with `DatabaseFailed`. A setting you change with SQL, like `set search_path`, lasts only for that one call.

SQLite stays the default for a single program and a single file. Switch to PostgreSQL when you need a shared server; you do not learn a second API.

## Common mistakes

- **Forgetting `bring db`.** Quill says `query is part of Quill's db module, which this program doesn't bring` and suggests the line.
- **Forgetting a permit.** For a SQLite file, `query` needs `permit read`, and `change` needs `permit write`. For PostgreSQL, you need `permit net` for the host (and `permit env` when the URL comes from `env`).
- **Pasting values into SQL**, like `"... where name = '{name}'"`. Write `:name` and pass `record name = name`.
- **Opening a second SQLite file from SQL**, with `attach` or `vacuum into`. The permit is for the file the call names, so Quill stops the program. Call `query` or `change` with the other file instead.
- **Using `?` in the SQL.** Other languages write `?` for a value; Quill fills values by name, so write `:id`.
- **Declaring money `real`.** A `real` column turns `0.10` into a binary fraction that isn't exactly 0.10. Declare money `text`.
- **Reading a column that isn't in the type**, or leaving out one that is. `select *` hands `as` every column. Columns the type doesn't name are ignored, but a missing one is `Invalid`.

## Try it

1. Make a table `guests` with a `name` and an `age`. Add three guests, then read them back as a type and say each name.
2. Read only the guests older than 30, with `where age > :age` and `record age = 30`.
3. Add `unique` to the `name` column, add the same guest twice, and handle the second `DatabaseFailed` with a message.
4. Write a `fn remove(name: text) -> number` that runs `delete from guests where name = :name` and gives back how many rows went.
5. Put a database behind the [web service](web.md) from the last chapter: `route POST "/bookings"` saves a booking, and `route GET "/bookings"` reads them all.
6. If you have PostgreSQL locally, set `DATABASE_URL` with `sslmode=disable`, add the permits, and run one of the examples against that URL instead of a file.
