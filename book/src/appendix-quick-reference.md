# Appendix A: Quick Reference

All of Quill on one page.

```quill
-- A comment
--- A doc comment
--- example: 1 + 1 == 2

name = "Amina"                  -- a value that can't change
price = 12.50                   -- numbers are exact decimals
in_stock = true                 -- true or false

var total = 0                   -- a value that can change
set total = total + price * 2   -- change it
var names = list of text        -- an empty list that can grow
add "Amina" to names            -- put an item at the end

say "Hi {name}, total {total}"  -- {} puts a value inside text
say """She said "hi"."""        -- three quotes: no backslash needed
say uppercase trim "  amina  "  -- tidy text: trim, uppercase, lowercase
say length of name              -- how many letters
say name starts with "Am"       -- also contains, ends with
say replace "a" with "4" in name
say join split "a,b,c" by "," with " / "

when
  total > 100 -> say "Free delivery"
  total > 20  -> say "Delivery: 5"
  else        -> say "Delivery: 10"

check total == 25.00            -- a test

size = when                     -- a when that gives a value
  total > 20 -> "big"
  else       -> "small"
say size

for i in 1..3                   -- 1, then 2, then 3
  say i

hobbies = list "coding", "reading"
say hobbies at 1

address = record city = "Anytown"
say address.city

fn double(n: number) -> number
  return n * 2
say double(21)

fn half(n: number) -> number
  require n >= 0                -- what the caller must pass
  ensure result <= n            -- what half promises to give back
  return n / 2
say half(21)

fn book(guests: number where 1..500) -> text   -- 1 through 500
  return "{guests} guests"
say book(120)

fn rows(guests: whole number) -> whole number  -- 1.5 isn't taken
  return round up guests / 8
say rows(30)

type Act                        -- every Act has these fields
  name: text
  fee: USD where 1 USD..500000 USD

act = Act name = "Brass", fee = 150000 USD
roster = list act
say sum fee of roster
say sum of list 2, 3, 5                        -- a plain list needs no field
say average of list 2, 3, 5
say list 3, 5, 2 sorted                         -- also: sorted by highest
say list 3, 5, 2 where it > 2                   -- it is each item
say get fee of roster
say get name of roster where fee > 100000 USD   -- only some records
say count of roster                             -- how many
say average fee of roster                       -- the typical amount
say get name of roster sorted by highest fee    -- in order, highest first
say split 100 USD into 3                        -- no cent lost
say round 10.125 USD to cents                   -- half to even
say round half up 12.345 AED to cents           -- 12.35 AED, like Math.round
say 20% of 500 USD
say convert 100 USD to EUR at 0.92              -- the rate is written

seed 1                                          -- same draws every run
say random 1..10                                -- a whole number, ends included
say pick from list "a", "b", "c"                -- one item
say hash "desk"                                 -- SHA-256 as 64 hex letters

say today in "Asia/Dubai"                       -- the date now there
show = time "2026-12-05 20:00" in "Asia/Dubai"  -- a moment, on a Dubai clock
say show - 2 hours                              -- move by a duration
say days between today and show.date            -- whole days from one to the other
say show.weekday                                -- year, month, day, weekday, hour, ...

up = record place = "Up Station", acts = list "Bamenda Brass"
old = record place = "Old Town", acts = list "Market Drums"
desk = record bookings = list up, old
say get place of desk.bookings
```

```output
Hi Amina, total 25.00
She said "hi".
AMINA
5
true
Amin4
a / b / c
Delivery: 5
big
1
2
3
coding
Anytown
42
10.5
120 guests
4
150000 USD
10
3.33333333333333333333
2, 3, 5
3, 5
150000 USD
Brass
1
150000 USD
Brass
33.34 USD, 33.33 USD, 33.33 USD
10.12 USD
12.35 AED
100 USD
92 EUR
9
a
49be417ad74080a0031b636b44cfc26fdd0065492d6cd3b033960c4414955cf7
2026-12-04
2026-12-05 18:00 Asia/Dubai
1
Saturday
Up Station, Old Town
```

## Kinds of values

| Kind | Examples |
|---|---|
| Text | `"Hello"`, `"Hi {name}"`, `"""He said "hi"."""` |
| Number | `42`, `0.10`, `-3.5` |
| true/false | `true`, `false`, `total > 10` |
| list | `list "coding", "reading"`, `hobbies at 1` |
| record | `record city = "Anytown"`, `address.city` |

## Operators, tightest first

| Operators | Meaning |
|---|---|
| `( )` | brackets |
| `-x` | negative |
| `*` `/` `%` | multiply, divide, remainder |
| `+` `-` | add, subtract (numbers only) |
| `==` `!=` `<` `<=` `>` `>=` | compare |
| `not` | not |
| `and` | both |
| `or` | either |

## Escapes inside text

`\n` new line · `\t` tab · `\"` quote · `\\` backslash · `\{` `\}` braces

Blocks (`when`, `for`, `fn`, `record`) are indented by exactly 2 spaces.

## Reserved words

`say` `check` `var` `set` `when` `else` `for` `in` `list` `record` `of` `at` `get` `sum` `with` `fn` `return` `maybe` `found` `missing` `fails` `fail` `on` `try` `require` `ensure` `where` `type` `round` `split` `convert` `today` `now` `bring` `permit` `allow` `as` `ask` `route` `respond` `true` `false` `and` `or` `not`

`fn double(n: number) -> number` names a calculation. `return n * 2` is the value the call becomes, and `double(21)` calls it. Leave off `->` when the function only does work, and call it on its own line. Each parameter has its own kind (`text`, `number`, `whole number`, `true/false`, a currency such as `USD`, `maybe` one of those, or `list of` one of those). The kind after `->` is the only kind `return` may give back.

`100 USD + 50 USD` is money. Two currencies cannot be added. `-> maybe number` might be `found` or `missing`, and `when` has to handle both; `price == missing` and `price != missing` just ask whether it is there. `fails Declined` names a failure, `fail Declined` leaves with it, and the caller writes `on Declined` or `try`. `fail Declined "the card has expired"` gives a reason, and `on Declined why -> say why` reads it; Quill's own failures, like `Invalid` and `DatabaseFailed`, carry reasons too. `on Declined -> say "..."` runs and stops; `on Declined -> "declined"` uses that value and carries on. `check charge(0 USD) fails Declined` is a test that the call fails, and a text after the name tests its reason. `transaction "data/shop.db"`, with its changes indented below, keeps them together: all kept at the end, or all undone when one fails, then `on DatabaseFailed` under it after the block runs. `require` says what has to be true when a function is called, and `ensure` says what is true when it gives back; `result` is the value it gives back. `guests: number where 1..500` gives a parameter its range, ends included. `round total to cents` rounds half to even (`round up`/`round down` choose a side, and `round half up` sends exact halves up, like JavaScript); `split 100 USD into 3` and `split fee by list 70, 30` never lose a cent; `20% of fee` takes a percent; `convert 100 USD to EUR at 0.92` changes currency at the rate you write. `bring billing` uses the functions and types in billing.quill, next to the file. `permit read "config"` (also `write`, `net`, `env`) says what the program may touch; `read_file`, `write_file`, `file_exists` and `env` need it. `body as Booking` reads JSON as a type and fails with `Invalid` when it doesn't fit; `json(value)` writes JSON. `bring http` adds `fetch(url)`, `post(url, body)` and `send(method, url, body, headers)`; each gives back `status` and `body`, needs `permit net`, and fails with `NetworkDown`. `bring ai` adds `ask "question"` (text) and `ask "question" as Review` (checked against the type); it fails with `ModelFailed` (and `Invalid` with `as`), and `permit env "ANTHROPIC_API_KEY"` or `"OPENAI_API_KEY"` chooses the provider. `bring web` adds `route GET "/path/{name}"` and `respond 200, value` (text as is, anything else as JSON; headers as a third list); `request.headers.authorization` reads a header; `allow origin "https://…"` lets that site call every route; `quill run` serves on `PORT` (8080), answers many requests at once, refuses bodies over 1 MB with `413`, and logs `POST /path 201 12ms`. `bring db` adds `query(target, sql, values)`, which reads rows as JSON text for `as list of Booking`, and `change(target, sql, values)`, which changes rows and gives back how many; a file path uses SQLite (`permit read` / `permit write`), a `postgres://` URL uses PostgreSQL (`permit net`); `:name` in the SQL is filled from the field `name` of the `values` record; both fail with `DatabaseFailed`. `type Act` names the fields every `Act` has; `Act name = ..., fee = ...` makes one, with every field and its rules checked.

`trim`, `uppercase`, and `lowercase` tidy text. `length of name` counts its letters. `name contains "Dr"`, `starts with`, and `ends with` are true or false, and `hobbies contains "coding"` looks in a list. `replace "-" with " " in code` changes every `-`. `split line by ","` cuts text into a list, and `join names with ", "` puts it back together. None of these words is reserved.

`today` is the date now and `now` the time now, in UTC; `today in "Asia/Dubai"` and `now in "Asia/Dubai"` are there. `date "2026-12-04"` and `time "2026-12-04 18:30" in "Asia/Dubai"` write one. `3 days`, `2 hours`, and `1 month` are durations: `today + 3 days`, `show - 2 hours`. `days between a and b` counts whole days (and `hours`, `minutes`, `seconds` between times). `show in "Europe/London"` is the same moment on a London clock. A date has `year`, `month`, `day`, `weekday`; a time also has `hour`, `minute`, `second`, `date`, `zone`. `date` and `time` are kinds for fields. `QUILL_NOW=2026-12-04T10:00:00Z` fixes the clock for tests.

`bring math` adds `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan2` and `radians` (angles in radians), with answers to 15 digits after the point.

`bring passwords` adds `hash_password(password)`, text to store in place of the password (Argon2id, salted), and `check_password(password, stored)`, `true` or `false`. Compare with `check_password`, never `==`.

`bring sessions` adds `issue_token()`, a 64-letter hex token to send once (store `hash token`), and `bearer of request`, `maybe text` for the token after `Authorization: Bearer …`.

`random 1..100` draws a whole number from 1 through 100. `pick from names` chooses one item. `hash secret` is SHA-256 as 64 lowercase hex letters, and isn't for passwords. `seed 42` makes later `random` and `pick` draws the same every run. None of these words is reserved.

`at` picks one list item: `hobbies at 1` reads the first, and `set hobbies at 2 = "writing"` changes that one item. `hall with paid = true` is a copy of a record with that field changed. `add "Kofi" to guests` puts an item at the end of a `var` list, and `morning + evening` joins two lists of the same kind. `of` is required only for an empty list: `list of text`, `list of number`, or `list of true/false`. A list that already has items leaves `of` out.

`type Status is one of pending, paid, refunded` is a choice type, and `Status.paid` one of its values. `when status`, then `pending -> ...` and `paid, refunded -> ...`, must handle every choice or end with `else`. `label = when status`, then `paid -> "done"`, gives a value the same way, and so does `when find_price(x)`, then `found p -> p` and `missing -> 0`. JSON and databases keep a choice as its name.

`sum fee of roster` adds the fee of each record, and `sum of prices` the items of a plain list; `average of prices` is their average. `get fee of roster` takes that field as a list. `get place of desk.bookings` reads a field of a list on a record, and `get gpa of school.acceptances` reads a field of a nested record. Give that record a name before the dot: `first = desk.bookings at 1`, then `first.place`. `get bookings with acts in desk` is the longer form: it names the list and the field embedded in it. `roster where fee > 100000 USD` keeps the records whose condition is true; inside it, a field is read by its name, and it works after `get ... of` and `sum ... of`. In a plain list, `it` is each item: `prices where it > 100`. `count of roster` is how many records there are. `sum fee of roster by city` is one row for each city with its total `fee`, `count of roster by city` one row with its `count`, and `average fee of roster by city` one with its average `fee`. `first of roster where id == 7` is a maybe: the first record that matches, or `missing`. `average fee of roster` is the sum divided by how many, with money rounded to cents. `roster sorted by fee` puts the lowest first, and `sorted by highest fee` the highest. A plain list needs no field: `prices sorted`, or `prices sorted by highest`. `count`, `average`, and `sorted` are words only in those places, so they stay free as names. A missing amount is left out. `for` stays when each record needs its own step.

## Commands

| Command | What it does |
|---|---|
| `quill run FILE.quill` | run a program |
| `quill check FILE.quill` | find mistakes without running |
| `quill format FILE.quill` | tidy the layout; `quill format .` tidies the whole folder |
| `quill test` | run every test in this folder |
| `quill test shop` | run the tests in the folder `shop` |
| `quill explain FILE.quill:N` | show how Quill read line N |
| `quill new NAME` | start a project; a menu offers the templates |
| `quill new NAME TEMPLATE` | start one from a template: `app`, `learn`, `starter`, `backend`, `integration`, `webhook`, `ai`, `ai-backend`, `finance`, `banking`, `automation`, `library` |
| `quill tokens FILE.quill` | show the pieces Quill read |
| `quill update` | choose a version of Quill to install (also `quill upgrade`) |
| `quill update VERSION` | install that version, or `latest` |
| `quill help` | show help |
| `quill version` | show the version |
