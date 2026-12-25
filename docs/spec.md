# Quill Language Specification

**Version 0.1 draft**, describing Quill as implemented in release v0.8.2.

This document says exactly what Quill programs mean. The [README](https://github.com/Ngwangshalom/Quill#readme) shows where the language is going; this spec covers what works today, and marks planned features clearly in [§12](#12-planned-not-yet-implemented). When the implementation and this document disagree, that is a bug in one of them. Please [open an issue](https://github.com/Ngwangshalom/Quill/issues).

## Contents

1. [Programs and files](#1-programs-and-files)
2. [Lines, indentation and comments](#2-lines-indentation-and-comments)
3. [Words and names](#3-words-and-names)
4. [Kinds of values](#4-kinds-of-values)
5. [Writing values](#5-writing-values)
6. [Calculations and conditions](#6-calculations-and-conditions)
7. [Statements](#7-statements)
8. [`when` and `for`](#8-when)
9. [Tests: `check` and doc examples](#9-tests-check-and-doc-examples)
10. [When Quill finds mistakes](#10-when-quill-finds-mistakes)
11. [The `quill` tool](#11-the-quill-tool)
12. [Planned, not yet implemented](#12-planned-not-yet-implemented)
13. [Grammar summary](#13-grammar-summary)

---

## 1. Programs and files

A Quill program is a text file ending in `.quill`, written in UTF-8. Quill reads it from top to bottom and runs each statement in order.

Before 0.8, Quill files ended in `.ql`. Such a file still runs, checks and tests, with a note on standard error asking to rename it (in color in a terminal, unless the setting `NO_COLOR` is set), and `bring NAME` reads `NAME.ql` when there's no `NAME.quill`. A later version will stop reading `.ql` files.

Before anything runs, Quill reads the whole file and checks it (§10). If it finds any mistake, nothing runs at all.

## 2. Lines, indentation and comments

### 2.1 One statement per line

Each statement sits on its own line. There are no semicolons and no braces for blocks. A line ends at a new line character (`\n`, or `\r\n` on Windows).

```quill
name = "Amina"
say name
```

Blank lines are ignored.

### 2.2 Indentation

Indentation marks a block: lines that belong to the line above them. Today, the cases of a `when`, the body of a `for` (§8), and the fields of a `record` (§5.5) are indented.

- A block moves in by **exactly 2 spaces** from the line above it. One space, four spaces, or any other width is a mistake.
- A deeper block moves in by another 2 spaces: 2, then 4, then 6.
- A block ends when a line returns to an earlier level. That line must land on a level of 2 spaces, in the same column as the line that opened the block.
- Indent with spaces. A tab is a mistake, because editors show tabs at different widths.
- Blank lines and comment lines never start or end a block.

```quill
when
  total > 100 -> say "Free delivery"    -- in the block
  else -> say "Delivery: 5"             -- in the block
say "Thanks!"                           -- back at the left: the block has ended
```

### 2.3 Comments

- `--` starts a comment. Everything after it on the line is ignored.
- `---` starts a doc comment, which documents the code that follows it. It is ignored when the program runs.
- `--- example:` is not a comment. It is a test (§9.2).

```quill
--- Adds 5% VAT to a price.
--- example: 100 * 1.05 == 105
vat = 1.05   -- the UAE rate
```

## 3. Words and names

### 3.1 Names

A name starts with a letter or `_`, followed by letters, digits or `_`. Letters from any language are allowed (`café`, `prix`). Names are case-sensitive: `total` and `Total` are different names.

A name can't start with a digit: `2x` is a mistake.

### 3.2 Reserved words

These words have a meaning in Quill and can't name a value, a parameter, a function, a type, a choice or a failure:

```
say  check  var  set  when  else  for  in  list  record  of  at  get  sum  with  fn  return  maybe  found  missing  fails  fail  on  try  require  ensure  where  type  round  split  convert  today  now  bring  permit  allow  as  ask  route  respond  true  false  and  or  not
```

A **field** may have the name of a reserved word: `type: text` in a type, `type = "paid"` in a record, `event.type`, `set event.type = "paid"`, `get type of events`, `sum fee of events by type`, `events sorted by type`. After `where`, a reserved word where a value has to start is the field of that name: `events where type == "paid"`. `today`, `now`, `true`, `false`, `missing` and `not` keep their meaning there, and a word that starts a value (`list`, `record`, `get`, `sum`, `found`, `try`, `round`, `split`, `convert`, `ask`) is the field only when a comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`) follows it. In `sorted by highest` and `sorted by lowest`, a following `where`, `with`, `at`, `and`, `or`, `in` or `as` isn't the field.

## 4. Kinds of values

Every value has a kind. The checker knows the kind of every value before the program runs, so it can catch mistakes like adding text to a number.

| Kind | Examples | What it's for |
|---|---|---|
| **Text** | `"Amina"`, `"Total: {total}"` | words and sentences |
| **Number** | `42`, `0.10`, `-3.5` | exact decimal numbers |
| **true/false** | `true`, `false`, `total > 10` | conditions |
| **list** | `list "coding", "reading"`, `list of text` | values in order, all one kind |
| **record** | `record city = "Anytown"` | named fields kept together |
| **date** | `today`, `date "2026-12-04"` | a day on the calendar (§8.19) |
| **time** | `now`, `time "2026-12-04 18:30" in "Asia/Dubai"` | a moment, shown in a time zone (§8.19) |
| **duration** | `3 days`, `90 minutes` | a length of time, to move a date or a time (§8.19) |

A name keeps the kind of the value it was created with for the whole program (§7.4).

Quill never turns one kind into another by itself. `"5"` is text, and `5` is a number.

### 4.1 Numbers are exact

Numbers are decimals, not binary floating point, so they never round by surprise:

```quill
say 0.1 + 0.2      -- 0.3
say 100 * 1.05     -- 105.00
```

- A number holds up to **38 digits** in total, before and after the point. A number written with more digits is a mistake, and a calculation whose result would need more stops the program with an error (§10.2).
- **Adding and subtracting are always exact. Multiplying is exact** whenever the exact answer fits in 38 digits. When it doesn't, and it has more than 20 digits after the point, it keeps as many of those as fit, up to 20, and the last is rounded half to even, as in dividing. An answer whose whole part needs more than 38 digits stops the program.
- **Dividing** keeps up to **20 digits** after the point, and fewer only when the answer would otherwise need more than 38 digits in total. When the answer needs more, the last digit is rounded half to even: `1 / 3` is `0.33333333333333333333`, and `2 / 3` is `0.66666666666666666667`.
- **The remainder** `a % b` has the sign of `a`: `7 % 3` is `1` and `-7 % 3` is `-1`. It works on decimals too: `7.5 % 2` is `1.5`.

### 4.2 How numbers are shown

A number keeps the digits after the point that it was written with, so prices stay looking like prices:

| Calculation | Shows | Rule |
|---|---|---|
| `0.10` | `0.10` | as written |
| `0.10 + 0.2` | `0.30` | adding and subtracting keep the most digits after the point |
| `2.5 - 0.5` | `2.0` | |
| `1.50 * 2` | `3.00` | multiplying keeps at least as many digits as the longer side |
| `10 / 4` | `2.5` | dividing drops trailing zeros... |
| `9.00 / 3` | `3.00` | ...but keeps at least as many digits as the longer side |

Comparing ignores trailing zeros: `0.10 == 0.1` is `true`.

### 4.3 How values are shown

`say` and `{}` inside text show values like this:

- Text: its characters, without quotes.
- Number: as described in §4.2.
- Money: the amount, a space, and the currency. The amount is shown in whole units (`90 USD`), or with every digit of the currency's smallest unit (`7.50 USD`, not `7.5 USD`; `1.500 KWD`). Digits smaller than that unit stay visible (`0.125 USD`). Most currencies have 2 digits. BIF, CLP, DJF, GNF, ISK, JPY, KMF, KRW, PYG, RWF, UGX, VND, VUV, XAF, XOF and XPF have none. BHD, IQD, JOD, KWD, LYD, OMR and TND have 3.
- true/false: the word `true` or `false`.
- list: the items separated by commas, or `an empty list` when there are none. `list "coding", "reading"` is shown as `coding, reading`. A list of records shows one record on each line, its fields on that line: `name: Amina, fee: 500 USD`.
- record: one field per line, as `name: value`. Inside text (`{}`), a record is one line, its fields separated by commas.
- A record inside another value (a field of a record, or an item of a list of records shown inside text) is shown in brackets on one line: `boss: (name: Amina, fee: 500 USD)`.
- date: year-month-day, `2026-12-04`.
- time: the date, the hour and minute, and the zone, `2026-12-04 18:30 Asia/Dubai`; seconds are shown when there are any (`18:30:15`). A zone with no name is shown as its offset, `+04:00`.
- duration: the count and the unit, `3 days`, `1 hour`.

## 5. Writing values

### 5.1 Text

Text is written between double quotes on one line: `"Hello, World!"`. Single quotes are a mistake.

Inside text, a backslash starts an escape:

| Write | To get |
|---|---|
| `\n` | a new line |
| `\t` | a tab |
| `\"` | `"` |
| `\\` | `\` |
| `\{` | `{` |
| `\}` | `}` |

Any other character after a backslash is a mistake.

**Text with quotes inside.** Text between three quotes holds `"` as itself, with no backslash needed. Escapes and `{}` still work:

```quill
say """She said "hi"."""
```

### 5.2 Values inside text

`{` and `}` inside text hold a value. Quill works out the value and puts it into the text, shown as in §4.3:

```quill
name = "Amina"
qty = 3
say "Hi {name}, that's {qty * 2} items"     -- Hi Amina, that's 6 items
```

- Any value or calculation can go inside `{}`, as long as it fits on the line.
- Only one value goes inside each pair of braces.
- Braces can't be empty, can't hold another `{`, and can't hold text in quotes. To use text, give it a name first.
- A `}` that doesn't close a `{` is a mistake. Write `\{` and `\}` to show braces themselves.

#### 5.2.1 Working with text

```quill
typed = "  Amina Okafor  "
name = trim typed
say length of name
say uppercase name
say name contains "Oka" and name starts with "Am"
say replace " " with "_" in name
parts = split "Amina,80,paid" by ","
say join parts with " / "
say list "coding", "reading" contains "coding"
```

```output
12
AMINA OKAFOR
true
Amina_Okafor
Amina / 80 / paid
true
```

- `trim TEXT` is `TEXT` without spaces, tabs, or new lines at the start and the end. `uppercase TEXT` and `lowercase TEXT` change the case of every letter. Each gives back new text; the value it read doesn't change.
- `length of TEXT` is how many characters `TEXT` has, as a number. An accented letter such as `é` is one. `length of` a list is a mistake that suggests `count of` (§5.6).
- `TEXT contains PART`, `TEXT starts with PART`, and `TEXT ends with PART` are true/false. Capital and small letters are different. `LIST contains ITEM` is true when an item of the list equals `ITEM`, and `ITEM` must be the kind of the list's items. These bind like a comparison (§6.1): `email contains "@" and paid` is `(email contains "@") and paid`.
- `replace OLD with NEW in TEXT` is `TEXT` with every `OLD` changed to `NEW`. `OLD` can't be empty.
- `split TEXT by SEPARATOR` is a list of the texts between each `SEPARATOR`, in order, with the separators left out. Two separators side by side give an empty text between them. `SEPARATOR` can't be empty, and `split TEXT into ...` is a mistake; `into` shares out money (§8.7).
- `join LIST with SEPARATOR` is one text: the items of `LIST`, each shown as `say` shows it (§4.3), with `SEPARATOR` between them. The items are text, numbers, money, or true/false.
- Every value a tool reads must be text where the tool says text. A number becomes text inside braces: `length of "{year}"`.
- `trim`, `uppercase`, `lowercase`, `join`, and `replace` are tools only when a value follows them on the same line. Right against `(`, as in `trim(x)`, they call a function of that name; with a space, `trim (parts at 1)` is the tool. A call to `trim(x)` with no function `trim` is a mistake that says the tool takes no brackets. `length` is a tool only before `of`, `contains` only between two values, and `starts` and `ends` only before `with`. Everywhere else they are ordinary names.

#### 5.2.2 Chance: random, pick, hash, and seed

```quill
seed 1
ticket = random 1..1000
winner = pick from list "Amina", "Omar", "Sola"
code = hash "desk-key"
```

- `random LOW..HIGH` is a whole number from `LOW` through `HIGH`, both ends included. The range has the same shape as `for` (§7.1). `LOW` and `HIGH` are numbers. A part of a number, or `HIGH` smaller than `LOW`, stops the program (§10.2). A range too wide for Quill to draw from also stops.
- `pick from LIST` is one item of `LIST`. The kind is the list's item kind. An empty list stops the program (§10.2).
- `hash TEXT` is the SHA-256 of `TEXT` as 64 lowercase hex letters. The same text always gives the same letters.
- `seed NUMBER` is a statement at the top level or in a function. `NUMBER` is a whole number. Later `random` and `pick from` in that run follow from it, so checks can use them. Without `seed`, each run draws from the operating system's entropy. A web request that never writes `seed` gets a fresh source of chance.
- These are mistakes found before running: ends of `random` that aren't numbers; `pick from` of something that isn't a list; `hash` of something that isn't text; `seed` of something that isn't a number. When those values are only known while running, the same mistakes stop the program (§10.2), and a seed that isn't a whole number does too.
- `random`, `pick`, `hash`, and `seed` are tools only in those shapes. Right against `(`, as in `hash(x)`, they call a function of that name. `from` is an ordinary name everywhere else. Everywhere else `random`, `pick`, `hash`, and `seed` are ordinary names too.

### 5.3 Numbers

A number is written as digits, with an optional decimal point followed by more digits: `42`, `0.10`, `3.14159`.

- There must be a digit before the point: `.5` is not a number. Write `0.5`.
- A point with no digit after it is a field dot (§5.5), not part of the number. `3.` with no field name is a mistake. Write `3.0` for a number.
- Negative numbers are written with `-` in front (§6.1).

### 5.4 true and false

`true` and `false` are the two true/false values. Comparisons (§6.2) also produce them.

### 5.5 Lists and records

A **list** is values in order, all of one kind. The first item is at position 1.

```quill
hobbies = list "coding", "reading", "traveling"
say hobbies at 1
```

- Items are separated by commas. A comma with nothing after it is a mistake.
- Every item has the same kind. `list "coding", 2` is a mistake.
- An empty list names its kind: `list of text`, `list of number`, or `list of true/false`.
- `VALUE at POSITION` reads one item. `POSITION` is a whole number, and `1` is the first item. `0` and numbers that aren't whole are mistakes. A position past the end is found while running, unless both the list and the position are written out, in which case it is found before running.
- Square brackets are a mistake. The word is `list`.

A **record** is named fields.

```quill
address = record
  street = "123 Main St"
  city = "Anytown"
```

- On its own line, `record` is followed by an indented block. Each field is `NAME = value`, indented by exactly 2 spaces (§2.2).
- A short record can be written on one line: `record city = "Anytown", state = "CA"`.
- A record has at least one field. The same field name twice is a mistake.
- `VALUE.NAME` reads one field. A field that isn't there is a mistake, and Quill names the fields the record does have.
- Two records are the same kind when they have the same field names and each matching field has the same kind. The order of the fields does not change the kind.
- Braces are a mistake here. The word is `record`. Braces inside text still show a value (§5.2).

`set` can replace one item or one field when the list or record was created with `var`:

```quill
set hobbies at 2 = "writing"
set address.city = "Springfield"
```

The new value must match the item's or the field's kind. `for NAME in LIST` walks a list (§8.5).

`RECORD with NAME = VALUE, ...` is a copy of a record with some fields changed: `hall with paid = true`. `RECORD` is any value that is a record. Each `NAME` is a field it has, named once, and each `VALUE` is that field's kind (`missing` fits a `maybe` field). The copy has the record's kind, and the record itself doesn't change. A field the record doesn't have, or a value of another kind, is a mistake. A type's ranges (§8.11) are tested again when the copy is given to a function that takes the type. `with` after a value is this form only when a name and `=` follow it.

A list grows with `add` or `+`:

```quill
var guests = list "Amina"
add "Kofi" to guests
everyone = guests + list "Sola", "Omar"
```

- `add ITEM to NAME` puts `ITEM` at the end of the list `NAME`. `NAME` may be followed by fields and positions, like `add "b" to shop.items`, and it must be a list created with `var` (§7.3). `ITEM` must be the kind of the list's items. `add` on a value that isn't a list, or that isn't marked `var`, is a mistake.
- `add` is a statement only at the start of a line, followed by a value with a space between. `add(1, 2)`, right against the bracket, calls a function called `add`, and `add` stays free as a name.
- `LIST + LIST` is a new list: the items of the first, then those of the second. Neither list changes. Both must hold the same kind of item; an empty list (`list of number`) joins any list of its kind. A list and one item, like `guests + "Kofi"`, is a mistake that suggests `list "Kofi"` or `add`. `-`, `*`, `/` and `%` don't work on lists.
- A written list takes everything after `list` as its items. So that `list 1, 2 + list 3` isn't read as a list whose last item is `2 + list 3`, a written list whose last item adds a written list is a mistake that suggests `(list 1, 2) + (list 3)`. A written list ends before a comma that is followed by `NAME =`, so inside a record or after `with` the next field begins there: `record tags = list "a", "b", note = "x"` has two fields, and `tags` holds two items.

### 5.6 Asking for a field

`get`, `sum`, `count`, `average`, and `sorted by` read a list of records without a loop. `for` still walks the list when each record needs its own step (§8.5). A program can use either.

```quill
sisters = record name = "Nchang Sisters", fee = 80000 USD
brass = record name = "Bamenda Brass", fee = 150000 USD
roster = list sisters, brass
till = sum fee of roster
fees = get fee of roster
say till
say fees
```

```output
230000 USD
80000 USD, 150000 USD
```

A missing amount is left out of the sum:

```quill
fn fee_for(name: text) -> maybe USD
  when
    name == "Quiet Hour" -> return missing
    else -> return found 40000 USD

quiet = record name = "Quiet Hour", fee = fee_for("Quiet Hour")
drums = record name = "Market Drums", fee = fee_for("Market Drums")
roster = list quiet, drums
say sum fee of roster
```

```output
40000 USD
```

Several fields stay together on a smaller record. Name the record before the dot:

```quill
sisters = record name = "Nchang Sisters", age = 24, fee = 80000 USD
people = get name, age, fee of list sisters
person = people at 1
say person.name
say person.fee
```

```output
Nchang Sisters
80000 USD
```

A dot after `of` reads a field further in. One nested record gives that one value. A list on a record gives a list:

```quill
school = record
  name = "Harvard"
  acceptances = record gpa = 4.0

say get gpa of school.acceptances

up = record place = "Up Station", acts = list "Bamenda Brass", "Hilltop Duo"
old = record place = "Old Town", acts = list "Market Drums"
desk = record bookings = list up, old
say get place of desk.bookings
```

```output
4.0
Up Station, Old Town
```

`get` can also name the list and the field embedded in each record. One record, or a list of records, can hold that list:

```quill
up = record place = "Up Station", acts = list "Bamenda Brass", "Hilltop Duo"
old = record place = "Old Town", acts = list "Market Drums"
desk = record bookings = list up, old
tonight = get bookings with acts in desk
first = tonight at 1
say first.place

saturday = record day = "Saturday", bookings = list up
sunday = record day = "Sunday", bookings = list old
nights = list saturday, sunday
all = get bookings with acts in nights
second = all at 2
say second.place
```

```output
Up Station
Old Town
```

`count of` says how many items a list has. `average` divides the sum of one field by how many records have it. `sorted by` puts records in order of one field:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD
omar = record name = "Omar", score = 64, fee = 300 USD
john = record name = "John", score = 45, fee = 200 USD
students = list amina, omar, john
say count of students where score >= 50
say average score of students
say average fee of students
say get name of students sorted by score
say get name of students sorted by highest fee
```

```output
2
63
333.33 USD
John, Omar, Amina
Amina, Omar, John
```

- `sum NAME of LIST` adds `NAME` from each record. `NAME` is a number or money in one currency. The result is that number, or money in that currency. When the value after `of` is one record, the sum is that one amount: `sum fees of school`.
- `sum of LIST` adds the items of `LIST`, which are numbers or money in one currency. A `missing` item is left out. An empty list gives `0`, or `0` in the list's currency. A list of records, one record, or a value that isn't a list is a mistake. `sum of of LIST` adds a field named `of`.
- `get NAME of LIST` gives a list of `NAME` from each record.
- `get NAME { "," NAME } of LIST` gives a list of records. Each record keeps only the named fields, in the order they were written. The same field twice is a mistake. When the value after `of` is one record, one field comes back as that value, and several fields come back as one record. A dot after `of` reaches a field further in: `get gpa of school.acceptances`, `get place of desk.bookings`. `record = list at 1` then `record.name` reads a field of that item. `(list at 1).name` is the same value.
- A field that is `maybe` contributes only when it is `found`. `missing` is left out. When every money amount is missing, `sum` is `0` in that currency.
- `get NAME with NESTED in SOURCE` gives the list `NAME`. Each record in that list has the field `NESTED`. `SOURCE` is one record, or a list of records that each hold `NAME`. A list of records is gathered into one list.
- `LIST where CONDITION` gives the records of `LIST` whose `CONDITION` is true, in their order. Inside `CONDITION`, each field of the records is a name, and it hides a value of the same name; other values are read as usual. `CONDITION` must be true/false. When nothing matches, the result is an empty list. `where` may follow again: `students where score >= 50 where paid` keeps records for which both are true.
- When the items of `LIST` aren't records, `CONDITION` reads each item as `it`: `prices where it > 100 and it < 200`. `it` hides a value of the same name inside `CONDITION`, and is an ordinary name everywhere else. A `where` inside `CONDITION` has its own `it`. In a list of records, `it` is only a field with that name.
- `where` binds after a whole value, so its condition takes in `and` and `or`: `students where score >= 50 and paid`. After `of`, a `where` applies to the list before `get` or `sum` reads it: `sum fee of roster where paid == false` adds the unpaid fees.
- `first of LIST` is a maybe of the list's item kind (§8.8): `found` the item at position 1, or `missing` when the list is empty. `first of orders where id == 7` is the first record that matches; `first of roster sorted by highest fee` the highest. `LIST` that isn't a list is a mistake. `first` is a word only before `of`.
- `count of LIST` is how many items `LIST` has, as a number. `LIST` is any list; one record, text, or a number is a mistake. `count of roster where paid == false` counts the records that match.
- `sum AMOUNT of LIST by NAME`, `count of LIST by NAME` and `average AMOUNT of LIST by NAME` group the records of `LIST` by their field `NAME`. The result is a list with one record for each different value of `NAME`, in the order the values first appear in `LIST`. Each record has two fields: `NAME`, the value, then the group's total. A sum's total is named `AMOUNT` and follows the rules of `sum` (a `missing` amount is left out; a group whose amounts are all missing totals `0`). A count's total is named `count`. An average is named `AMOUNT` and follows the rules of `average`; a group in which every `AMOUNT` is `missing` stops the program (§10.2). An empty `LIST` gives an empty list. `where` and `sorted by` apply to `LIST` before it is grouped: `sum fee of orders where paid by city`. When `NAME` is a maybe, a record whose `NAME` is `missing` is left out, and the rows hold the value inside. `LIST` that is one record or not records, a `NAME` that is a list or a record, and `NAME` the same as `AMOUNT` are mistakes. `by` is a word only here and after `sorted`; inside the amount of `split`, `by` belongs to the `split`: `split sum fee of orders by list 70, 30`.
- `average NAME of LIST` is the sum of `NAME` divided by how many records have it. `NAME` is a number or money in one currency, and a `missing` amount is left out of both. Money is rounded to its currency's smallest unit, half to even (§8.7); a number keeps up to 20 digits after the point, as division does (§4.1). One record gives that one amount. When no record has an amount, the program stops (§10.2).
- `LIST sorted by NAME` gives the records of `LIST` in order of `NAME`, lowest first. `sorted by highest NAME` puts the highest first, and `sorted by lowest NAME` is the same as `sorted by NAME`. `NAME` is a number, money, or text. Numbers and money go from smallest to largest; text goes in alphabetical order, with capital and small letters compared together. Records with the same value keep their order. `NAME` that might be `missing`, a true/false field, or a list that is not records is a mistake. `sorted by` binds like `where`, and either may follow the other: `students where paid == false sorted by highest fee`.
- `average of LIST` is the average of the items of `LIST`, with the same rules: `LIST` holds numbers or money in one currency, a `missing` item is left out, money is rounded, and a list with no amount stops the program.
- `LIST sorted`, where the items of `LIST` are numbers, money, text, dates or times, gives the items in the same order, lowest first. `LIST sorted by lowest` is the same, and `LIST sorted by highest` puts the highest first. `LIST` itself doesn't change. A list with any other items, or with items that might be `missing`, is a mistake, and so is a list of records without a field. In a list of records, `sorted by highest` reads a field named `highest`.
- `count`, `average`, `sorted`, `by`, `highest`, and `lowest` are ordinary names everywhere else. `count` is a word only right before `of`, `average` only before `of`, or a field and `of`, `sorted` only right after a value, and `by` only after `sorted` or at the end of a `sum`, `count` or `average`: `var count = 0` and `fn average(total: number, many: number)` still work.
- The field names are checked before anything runs. A missing field, a list that is not records, or a `sum` of text is a mistake, and nothing runs. In a `where`, a name that is neither a field nor a value, a list that is not records, or a condition that is not true/false is a mistake.

## 6. Calculations and conditions

### 6.1 Operators

From the tightest binding to the loosest:

| Level | Operators | Works on | Gives |
|---|---|---|---|
| 1 | `( ... )` | anything | the value inside |
| 2 | `-a` | Number | Number |
| 3 | `a * b`, `a / b`, `a % b` | Number, Number | Number |
| 4 | `a + b`, `a - b` | Number, Number | Number |
| 4 | `a + b` | two lists of the same kind | a list: the items of `a`, then those of `b` |
| 5 | `a == b`, `a != b` | two values of the same kind | true/false |
| 5 | `a < b`, `a <= b`, `a > b`, `a >= b` | Number, Number | true/false |
| 6 | `not a` | true/false | true/false |
| 7 | `a and b` | true/false, true/false | true/false |
| 8 | `a or b` | true/false, true/false | true/false |

Operators on the same level work from left to right: `10 - 4 - 3` is `(10 - 4) - 3`, which is `3`.

So `1 + 2 * 3` is `7`, `n % 15 == 0` compares the remainder with `0`, and `not a == b` means `not (a == b)`.

### 6.2 Comparing

- `==` and `!=` compare two values of the same kind. Comparing different kinds, like `5 == "5"`, is a mistake rather than `false`, because it is almost never what was meant.
- `<`, `<=`, `>` and `>=` compare numbers only.
- Comparisons can't be chained: `1 < x < 10` is a mistake. Write `1 < x and x < 10`.

### 6.3 `and`, `or` and `not`

`and` and `or` stop as soon as the answer is known:

- In `a and b`, if `a` is `false`, `b` is not worked out.
- In `a or b`, if `a` is `true`, `b` is not worked out.

So a condition can protect a calculation:

```quill
say count != 0 and total / count > 10     -- never divides by zero
```

### 6.4 `+` doesn't join text

`+` only adds numbers. To build text from values, put them inside text (§5.2):

```quill
say "Hi " + name      -- mistake: Quill won't guess whether you meant to add or join
say "Hi {name}"       -- right
```

## 7. Statements

### 7.1 `say`

```quill
say VALUE
```

Shows the value (§4.3), followed by a new line.

### 7.2 Creating a value: `name = value`

```quill
total = price * qty
```

Creates a new name for a value. This value **can't change**.

- A name must be created before it is used. Quill reads from top to bottom.
- A name can only be created once in a program.
- A value can't be made from itself: `x = x + 1` is a mistake when `x` doesn't exist yet.

### 7.3 Values that can change: `var`

```quill
var visits = 0
```

Creates a value that can be changed later with `set`. Otherwise it follows the same rules as §7.2.

### 7.4 Changing a value: `set`

```quill
set visits = visits + 1
```

Changes a value created with `var`.

- The name must already exist, and it must have been created with `var`. Changing a value that isn't marked `var` is a mistake. This makes every change visible when you read the code.
- The new value must be the same kind as the old one. A Number stays a Number.
- `set NAME.FIELD = value` and `set NAME at POSITION = value` change one field or one item. The list or record itself must be marked `var`. The new value must match that field or item.
- `name = ...` on a name that already exists is a mistake, even for a `var`. Use `set` to change it.
- `add ITEM to NAME` changes a list created with `var` by putting one item at its end (§5.5). It follows the same rules about `var` as `set`.

### 7.5 `check` and `--- example:`

Tests. See §9.

### 7.6 `when`

Chooses what to do. See §8.

### 7.7 A value on its own

A line holding only a value or calculation, like `price * 2`, is a mistake, because nothing would happen to it. Quill suggests `say price * 2`, or `check ...` for a comparison.

## 8. `when`

`when` runs the first case whose condition is true:

```quill
when
  total > 100 -> say "Free delivery"
  total > 30  -> say "Delivery: 5"
  else        -> say "Delivery: 10"
```

### 8.1 Cases and `->`

The cases go on the lines below `when`, indented further than the `when`. Each case is one line:

```
CONDITION -> STATEMENT
```

**`->` separates the question from the answer.** It reads as "then": when `total > 100` is true, then `say "Free delivery"`.

- On the left of `->` is a condition, which must be true/false.
- On the right of `->` is the statement to run when that case is chosen, on the same line. When the line ends at `->`, the lines indented below it are the case's block instead (§8.3.1).
- `->` is only used inside `when`. Anywhere else it is a mistake.

`->` is used instead of `:` or `then` so the condition and the action are clearly separated even when lined up in a column, as above. The README uses the same arrow for matching `maybe` values and failures (§12), so it will always mean "in this case, do this".

### 8.2 How a `when` runs

1. Quill tests each condition in order, from the top.
2. The first case whose condition is `true` runs. No other case runs, even if its condition is also true.
3. `else` matches when no case above it was true. It is optional, and if present it must be the last case.
4. If no case is true and there is no `else`, nothing happens.

### 8.3 What a case can do

The statement after `->` can be `say`, `set`, `check`, `--- example:` or another `when`:

```quill
when
  logged_in -> when
    is_admin -> say "Welcome, admin"
    else     -> say "Welcome back"
  else -> say "Please log in"
```

A one-line case **can't create a value** (`name = ...` or `var name = ...`), because the value would only exist when that case runs. Create it before the `when` with `var`, then change it inside with `set`, use a `when` that gives a value (§8.4.1), or give the case a block (§8.3.1):

```quill
var label = ""
when
  total > 100 -> set label = "big order"
  else        -> set label = "order"
say label
```

#### 8.3.1 A block under `->`

When a case's line ends at `->`, the lines below it, indented further than the case, are its **block**. They run in order when the case is chosen:

```quill
total = 120
when
  total > 100 ->
    discount = total * 10 / 100
    say "Discount: {discount}"
    say "You pay {total - discount}"
  else -> say "You pay {total}"
```

- A block holds the statements a function body holds (`fn_body`, §13), plus `respond` inside a route and calls with `on` under them.
- Values created in a block, with `name = ...` or `var name = ...`, exist only inside that block. Using one after the block ends is a mistake that says where it was created. Each block may reuse a name another block used.
- `set` inside a block changes a value created outside it, as on a one-line case.
- `fn`, `route`, `type`, `bring`, `permit` and `allow` can't go inside a block; they are a mistake there.
- A block ends every path when its last line does (`return`, `respond` or `fail`). A line after one of those in the block can never run, and is a mistake.
- The same block form works after `found NAME ->` and `missing ->` (§8.8). It does not apply to `on NAME ->` or to a `when` that gives a value.

### 8.4 Rules

- A `when` must have at least one case.
- A `when` whose cases are conditions stands on its own line. `when VALUE` on one line opens a maybe (§8.8).
- A case that comes after `else` can never run, so it is a mistake.

#### 8.4.1 A `when` that gives a value

`when` at the end of a line, in the place of a value, chooses a value instead of a statement:

```quill
delivery = when
  total > 100 -> 0
  total > 30  -> 5
  else        -> 10
```

- It can stand wherever a whole value is written at the end of a line: after `=`, `var NAME =`, `set NAME =`, `say` and `return`. The cases are on the lines below, indented.
- Each case is `CONDITION -> VALUE` or `else -> VALUE`. The value is an expression, not a statement: `say`, `set` and the other statement words are a mistake there.
- The last case must be `else`, so there is always a value. A case after `else` is a mistake.
- Every condition must be true/false. Every case must give the same kind of value. `missing` fits only when the other cases give `found` values; the `when` is then a maybe.
- The cases are tested in order, and the value of the first true case is the value of the `when`. Only that case's value is worked out.
- `when VALUE` in the place of a value, with cases below it, gives a value too. `VALUE` is a choice (§8.11.1), with cases `CHOICE { "," CHOICE } -> VALUE` and an optional `else -> VALUE`, or a maybe (§8.8), with `found NAME -> VALUE` and `missing -> VALUE`. The cases follow the rules of `when VALUE` as a statement: every choice is handled or the last case is `else`, and a maybe has both `found` and `missing`. Every case gives the same kind of value, on the same line as its `->`; `missing` fits when the others are maybe values. `NAME` exists only in its case's value.

### 8.5 `for`

`for` repeats the lines under it for each number from the start through the end, including both:

```quill
for i in 1..3
  say i
```

This shows `1`, then `2`, then `3`.

```
for NAME in START .. END
  STATEMENT
```

- `START` and `END` are numbers. They are worked out once, before the first pass.
- The range is two dots. Three dots (`1...3`) is a mistake; write `1..3`.
- `NAME` holds the number for this pass. It exists only on the lines under the `for`. After the loop, the name is gone, unless a value with that name already existed. In that case the loop uses the name while it runs, and the earlier value is unchanged afterwards. The range sees the earlier value: `for i in i..12` when `i` is `10` counts from 10 through 12.
- The loop moves `NAME` to the next number by adding 1. `set` on that name is a mistake. To keep a total, create a `var` before the loop and change it with `set`.
- A value created under `for`, with `name = ...` or `var name = ...`, is created again on every pass and exists only on the lines under that `for`, below the line that creates it. Using it after the loop is a mistake that says where it was created. It can't have the name of a value that already exists, or of the loop's own name.
- If `START` is greater than `END`, the body never runs. `for i in 5..5` runs once.
- The body is indented further than `for`, and `for` stands on its own line.

`for` also walks a list, once for each item:

```quill
for hobby in hobbies
  say hobby
```

- `hobbies` is a list. It is worked out once, before the first pass.
- `hobby` holds the item for this pass. It exists only on the lines under the `for`, and `set` on that name is a mistake.
- The first pass takes the item at position 1. An empty list runs the body zero times.
- `for i in 1` with no `..` and no list is a mistake. A range needs `..`.

### 8.6 Functions

A function names a piece of work. A call runs it.

```quill
fn double(n: number) -> number
  return n * 2

say double(21)
```

This shows `42`.

```
fn NAME "(" [ parameter { "," parameter } ] ")" [ "->" kind ]
  STATEMENT

parameter = NAME ":" kind [ "where" bound ".." bound ]
kind      = "text" | "number" | "whole" "number" | "true/false" | "list" "of" kind
```

- The body is indented further than `fn`, and `fn` stands on its own line.
- `-> kind` means the function gives a value of that kind back. Every path through the body has to reach `return VALUE`, and that value has to be the named kind. Parameters may each have their own kind. The kind after `->` is the only kind `return` may give back. Quill does not convert one kind into another.
- With no `-> kind`, the function gives nothing back. Call it on its own line. `return` on its own leaves the function early. A value after `return` is a mistake until the function names a kind after `->`.
- A parameter exists only inside the function. It is not a `var`. Names created in the body exist only inside the function, and they are created again on every call.
- A function does not see values created outside it. Pass them in as parameters.
- A function can call itself, and it can call a function written above it.
- `return` outside a function is a mistake.
- A parameter's kind is `text`, `number`, `whole number`, `true/false`, a currency such as `USD`, a type such as `Booking` (§8.11), `maybe` one of those, or `list of` one of those. Kinds are written in lowercase; `Int` and `Text` are not kinds.
- `whole number` is a `number` with nothing after the point (`3.0` is whole). It is the same kind as `number` everywhere: either fits where the other is named, and `whole` is a word only before `number`. What differs is a test, that the value is whole, or that every number is in `list of whole number`, or that a `found` value is in `maybe whole number`. It is tested for a parameter when the function is called, before the parameter's range; for the value after `return`, before every `ensure`; for a type's field, wherever the field's range is tested (§8.11); and by `as` (§8.14). A written number that isn't whole is a mistake found before running, and so is a value Quill can work out by the rules for calls tried before running (§8.10); any other stops the program (§10.2). An empty list can't be `list of whole number`; it is `list of number`.
- The first line of the body may be `fails NAME { "," NAME }`. A failure name starts with a capital letter. `fail NAME` leaves the function with that failure, and the name has to be in the list.

### 8.7 Money

An amount is a number, a space, and a currency of three capital letters.

```quill
say 100 USD + 50 USD
```

This shows `150 USD`.

- `+` and `-` need two amounts in the same currency. Different currencies are a mistake.
- `*` and `/` can combine an amount with a plain number: `100 USD * 0.90`, `100 USD / 2`. A number can also come first in a multiplication.
- The currency is the kind in a function: `price: USD`.
- A currency written in lowercase, such as `usd`, is a mistake. Write `USD`.
- "Cents" below means the currency's smallest unit (§4.3).

```
round [ "up" | "down" | "half" "up" ] VALUE [ "to" ( "cents" | VALUE "places" ) ]
split VALUE "into" VALUE
split VALUE "by" VALUE
VALUE "%" "of" VALUE
convert VALUE "to" CURRENCY "at" VALUE
```

- `round VALUE` rounds a number or money to a whole number. `to N places` keeps `N` digits after the point, with `N` a whole number from 0 to 20; the result has exactly `N` digits. `to cents` is for money and keeps the currency's smallest unit. Plain `round` goes to the nearest value, and exactly half goes to the even digit (`10.125` → `10.12`, `10.135` → `10.14`). `round up` goes to the next larger value, and `round down` to the next smaller one (`round up -2.1` is `-2`). `round half up` goes to the nearest value, and exactly half goes to the larger value, as JavaScript's `Math.round` does (`12.345` → `12.35`, `10.124` → `10.12`, `-2.5` → `-2`).
- `split AMOUNT into COUNT` gives a list of `COUNT` amounts in whole cents that add up to `AMOUNT`. `COUNT` is a whole number, from 1 to 1,000,000; otherwise the program stops. Each part is `AMOUNT / COUNT` rounded down to cents, and the cents left over go one each to the first parts: `split 100 USD into 3` is `33.34 USD, 33.33 USD, 33.33 USD`.
- `split AMOUNT by SHARES` gives one amount for each number in the list `SHARES`, in proportion to it. Shares are zero or more, and at least one is above zero. Each part is rounded down to cents, and the cents left over go one each to the first parts.
- `split` needs an amount with no part smaller than a cent; otherwise the program stops. Round it first.
- When the value after `split` is text, `split TEXT by SEPARATOR` cuts it into a list of text instead (§5.2.1).
- `P% of VALUE` is `VALUE * P / 100`, for a number or money. `P` is a number.
- `convert AMOUNT to CURRENCY at RATE` is money in `CURRENCY`: `AMOUNT * RATE`. `RATE` is a number above zero. Converting to the same currency is a mistake.
- These are mistakes found before running: `round` of something that isn't a number or money; `to cents` on a number; places that aren't a whole number from 0 to 20; `split` of something that isn't money, `into` a count that isn't a whole number of at least 1, or `by` something that isn't a list of numbers; `% of` a value that isn't a number or money; `convert` of something that isn't money, to the same currency, at a rate that isn't a number or is a written value of zero or less. When those values are only known while running, the same mistakes stop the program (§10.2).
- `round`, `split` and `convert` are reserved words (§3.2). `up`, `down`, `half`, `to`, `cents`, `places`, `into` and `by` are ordinary names everywhere else.

### 8.8 Maybe

`-> maybe KIND` means the function gives back that kind, or gives back nothing.

- `return found VALUE` gives the value back. The value's kind is `KIND`.
- `return missing` gives nothing back. It is allowed when the function's result is a maybe.
- `when VALUE` opens a maybe. The cases are `found NAME -> STATEMENT` and `missing -> STATEMENT`, or either with a block below it (§8.3.1). Both are required. `NAME` exists only in the `found` case: on its line, or in its block.
- Using a maybe with `say`, or as a number, is a mistake. Open it with `when` first.
- `VALUE == missing` is `true` when the maybe `VALUE` is missing, and `VALUE != missing` when it is found; `missing` may stand on either side. It needs no `when`, so it fits after `where`: `orders where city != missing`. `VALUE` that is not a maybe is a mistake, because it can never be missing.

### 8.9 Failures

A function names the failures it can leave with. The caller handles each one, or passes them on.

```quill
fn charge(amount: USD) -> text
  fails Declined
  when
    amount <= 0 USD -> fail Declined
    else -> return "paid"
```

- `fails` goes at the top of the function, with any `require` and `ensure` lines (§8.10).
- `var name = charge(...)` (or `name =`, or `set name =`), then indented `on NAME -> ...` for every declared failure. On success the value is stored and the program continues. On failure the matching `on` line decides:
  - `on NAME -> STATEMENT` (`say`, `set`, `check`, `when`, `fail`, `return`, ...): the statement runs and the program stops, so later lines cannot use a value the call never gave back. Inside a function, it leaves the function, and a function that gives a value back must `return` on that line.
  - `on NAME -> VALUE`: the value is stored in place of the call's answer, and the program continues. It must be the kind the call gives back (`missing` fits a maybe).
  - Each `on` line chooses for itself, so one failure can give a value while another stops.
- A call on its own line gives nothing back, so the `on` lines under it run statements. A call after `->` there, like `on Oops -> log("x")`, is run as a statement; any other value is a mistake.
- `try call` is an expression inside a function whose `fails` list includes every failure of that call. It passes those failures upward. `try` on a line by itself is a mistake (§7.7); a call on its own line passes a failure upward with `on NAME -> fail NAME`.
- A call that can fail, with no `on` and no `try`, is a mistake, except in `check ... fails` (§9.1). This holds for a call inside another call's parentheses too: `on` lines handle the outer call only.
- `fail NAME TEXT` leaves with a reason: `fail Declined "the amount is {amount}"`. `TEXT` is any text value; anything else is a mistake. `fail NAME` with no reason has `NAME` as its reason, except on an `on NAME` line, where it passes on the reason of the failure being handled. `try` passes the reason on unchanged.
- `on NAME REASON -> ...` names the reason: `REASON` is a text value that exists only on that `on` line, in its statement or value. It may hide a value of the same name there. `REASON` can't be one of Quill's own words. `on NAME -> ...` ignores the reason.
- Quill's own failures carry reasons: `Invalid` says what didn't fit (`guests is 900, but it has to be from 1 through 500`); `FileMissing` and `CantWrite` name the file; `NetworkDown` the host and what went wrong; `DatabaseFailed` the database's message, such as `UNIQUE constraint failed: users.email`; `ModelFailed` the model service's answer. The words of these reasons may change between versions; a program compares the failure's name, not its reason.
- A failure that reaches the top of the program unhandled stops it, naming the failure and its reason.

### 8.10 Contracts: `require`, `ensure` and `where`

A function can state what has to be true when it is called, and what it promises is true when it gives back.

```quill
fn withdraw(balance: USD, amount: USD) -> USD
  require amount > 0 USD
  ensure result >= 0 USD
  return balance - amount
```

- `require VALUE` and `ensure VALUE` go at the top of the function, before its first other line. They may be mixed with `fails` in any order. A function can have any number of each.
- `VALUE` is a condition: it must be true/false (§6). Only one condition fits on a line; join conditions with `and`.
- `require` can read the parameters. Every `require` is tested in order when the function is called, before its first line runs.
- `ensure` can read the parameters and `result`, the value the function gives back. Every `ensure` is tested in order at each `return`, after the value is worked out and before the function leaves. A function that leaves with `fail` does not test its `ensure` lines.
- `result` is defined only inside `ensure`. Elsewhere it is an ordinary name.
- A parameter can carry a range: `guests: number where 1..500`. The parameter's kind must be `number`, `whole number` (both ends are then whole) or a currency. Each end is a written number or amount, optionally with a leading `-` (`-40`, `0 USD`), of the same kind as the parameter, and the first is not larger than the second. The range includes both ends. When the function is called, each parameter's range is tested in order, before every `require`.
- When a call passes a written number or amount outside a range, that is a mistake found before running (§10.1). Any other value outside the range stops the program (§10.2) with the function's name, the parameter, the range, its value, and the line of the call.
- When a contract is true, nothing happens. When it is false, the program stops (§10.2) with the function's name, the condition, and the value of every name it read. A broken `require` also names the line of the call.
- **Calls tried before running.** When every argument of a call is a written value, a name that never changes and was created from written values, or a calculation, list or record made of these (a record made as a type included), Quill tries the call before running the program. A `require`, `ensure` or `where` that it breaks, in that function or in one it calls, is a mistake found before running (§10.1), reported with the same message and the line of the call that was tried. A call made only of written values is tried even on a line that might not run. A call that reads a name is tried only when its line is sure to be reached: not in a case of a `when`, in a loop, after `and` or `or`, or after a line that can leave first (`return`, `fail`, or an `on` line that stops). A call is not tried when an argument, or a name it reads, is a parameter, is changed with `set` or `add`, is given by `for` or `found`, comes from a function, is chosen by `when`, `and`, `or` or `on`, or is a copy made with `with`.
- Trying a call has no effects. The trial ends, with nothing reported, when the function reaches `say`, `check`, one of Quill's own functions, `ask`, `random`, `pick from`, `seed`, `transaction`, `today` or `now`; when it leaves with a failure or stops with another mistake; or when it works for too long. The contract is then tested while running.
- These are mistakes: `ensure` on a function with no `->`; `require` that reads `result`; a parameter called `result` in a function with an `ensure`; a condition that isn't true/false; `require` or `ensure` outside a function or below its first other line; a second `fails` line; `where` on a parameter that isn't a number or a currency, on the kind after `->`, with an end that isn't a written value, with an end of another kind, or with its ends in the wrong order.
- Contracts are not tests: `quill test` does not count them.

### 8.11 Types

A type names the fields every record of that kind has.

```quill
type Booking
  venue: text
  guests: number where 1..500
  fee: USD

hall = Booking venue = "Town Hall", guests = 120, fee = 500 USD
```

```
type NAME NEWLINE INDENT { NAME ":" kind [ "where" bound ".." bound ] NEWLINE } DEDENT
NAME field { "," field }
NAME NEWLINE INDENT { field NEWLINE } DEDENT
```

- A type is written at the top level of a file. Its name starts with a capital letter and is not three capitals (those are currencies). Each field is on its own line, with a kind as in §8.6 and an optional range as in §8.10. A type can be used above the line that writes it.
- `NAME field, ...` makes a record of the type. It has every field of the type, each of the field's kind, and no others. A `maybe` field is given `missing` or `found VALUE`. The record's fields are kept in the type's order.
- A record of a type is a record (§5.5): `.`, `get`, `sum` and `where` read it, and it is shown like any record.
- A field's range is tested each time a record of the type is made. A written number or amount outside it is a mistake found before running, and so is a value Quill can work out by the rules for calls tried before running (§8.10); any other value stops the program (§10.2), naming the type, the field, the range and the value.
- Where a kind names a type (`b: Booking`, `-> Booking`, `list of Booking`), a record with the same fields and kinds fits. A function with a parameter of a type tests that type's ranges and whole numbers when it is called, before its own `require` lines.
- These are mistakes: a type name that isn't capitalized; two types with the same name; a type with no fields, or two fields with the same name; a type inside a function; a kind naming a type that doesn't exist; a type that holds itself, directly or through `maybe`, `list of` or another type; a record of a type with a field missing, an unknown field, or a field of the wrong kind.

#### 8.11.1 Choices

A choice type names every value it can be.

```quill
type Status is one of pending, paid, refunded

fn label(status: Status) -> text
  when status
    pending -> return "waiting"
    paid, refunded -> return "done"
```

```
type NAME "is" "one" "of" CHOICE { "," CHOICE }
NAME "." CHOICE
"when" value NEWLINE INDENT ( CHOICE { "," CHOICE } | "else" ) "->" body ... DEDENT
```

- A choice type is written at the top level, like any type (§8.11), and names one or more choices. A choice is a name that starts with a small letter; it can't be one of Quill's own words (§3.2), and each is written once. `is` and `one` are Quill's words only here, after `type NAME`; elsewhere they are ordinary names.
- `NAME.CHOICE` is a value of the type. A choice that isn't one of the type's is a mistake that names the choices. `NAME` alone, as a value, is a mistake.
- A choice type is a kind (§8.6): a field, a parameter, `-> Status`, `list of Status`, `maybe Status`. Two choice types are different kinds, even when their choices are the same. `==` and `!=` compare two choices of one type. A choice is not text: comparing it with text, `<` and the other orderings, calculations, `sorted by` and `where` ranges on it are mistakes.
- `say` and `{...}` in text show the choice's name: `paid`.
- `when VALUE` on a choice is followed by cases, each a list of choices separated by commas, or `else`, then `->` and a statement or an indented block (§8.3). Exactly one case runs: the one that names the value's choice, or else `else`. Every choice must be named by a case, or the `when` must end with `else`. These are mistakes: a choice missing with no `else`; a choice named twice; a name that isn't a choice of the type; a case after `else`; an `else` when every choice is already named; `found` or `missing` on a choice; `Status.paid ->` instead of `paid ->`; choice cases under a `when` whose value isn't a choice.
- In JSON (§8.14) a choice is a string with its name. `as` reads only one of the type's names; any other value is `Invalid`. `TEXT as Status` also reads a plain name without JSON's quotes, such as `paid` from a query parameter. A database (§8.18) keeps it as text, and `query ... as` checks it the same way. `ask ... as` (§8.16) gives the model the list of choices.

### 8.12 Bringing in files: `bring`

A program can use the functions and types written in other files.

```quill
bring billing
bring "shared/money.quill"
```

- `bring NAME` reads `NAME.quill` in the folder of the file that writes it. `bring "PATH"` reads the file at `PATH`, counted from that folder, with `/` between folders; it must end in `.quill`. `bring` goes at the top level of a file.
- A brought file holds `fn`, `type`, `route` (§8.17) and `bring` lines, comments, and its own tests. Its functions and types can be used by name in the program, as if written above its first line. Its routes are served when the program is run, with the program's own routes. Its `check` and `--- example:` lines run only when that file itself is run or tested. Any other line in a brought file is a mistake, including `permit` (§8.13) and `allow origin` (§8.17), which belong to the program that is run.
- A file that writes `route` brings `web` itself, and so does the program that is run when any file it brings writes one.
- A file brought twice, directly or through other files, is read once. Files that bring each other in a circle are a mistake.
- A function or type name written in two different files is a mistake, and so is a route with the same method and path.
- A problem in a brought file is reported with that file's name and line.
- `web`, `db`, `ai`, `http`, `math`, `passwords` and `sessions` name Quill's modules. `bring web` brings the module, not a file. The functions a module gives, like `fetch` (§8.15) and `query` (§8.18), exist only in a program that brings it; elsewhere their names are free for values and functions.

### 8.13 Permits, files and settings

A program touches nothing outside itself unless it permits it.

```quill
permit read "config"
permit write "reports"
permit env "STRIPE_KEY"
permit net "api.stripe.com"
```

- `permit KIND "TARGET"` goes at the top level of the program that is run. `KIND` is `read` or `write` (a file or folder), `net` (a host), or `env` (a setting). A brought file (§8.12) can't contain a permit.
- A file or folder permit covers that path and everything inside it, with `.` and `..` worked out first, so `..` can't leave a permitted folder. `"."` covers the program's folder and everything below it. Paths are counted from the program's folder.
- A file permit is compared with where the file really is, after `..` is worked out and then every link is followed. A link inside a permitted folder to a place no permit covers is a mistake (§10.2). A permitted folder may be a link itself.
- `permit net` names a host such as `api.stripe.com`, or `*.example.com` for every host below that domain, without `https://` or a path. A host without a port allows any port. The host compared is the one the request connects to, however the address is written; for a PostgreSQL URL, every host it names, also in `?host=` and `?hostaddr=`, needs a permit.
- `permit env` names one setting, made of letters, digits and `_`.
- Quill's own functions:

| Function | Gives back | Fails with | Needs |
|---|---|---|---|
| `read_file(path: text)` | the file's text | `FileMissing` | `permit read` |
| `write_file(path: text, text: text)` | nothing; makes missing folders | `CantWrite` | `permit write` |
| `file_exists(path: text)` | `true/false` | | `permit read` |
| `env(name: text)` | `maybe text` | | `permit env` |
| `json(value)` | the value as JSON text (§8.14) | | |

- A call whose path or name is written as text in the call is checked against the permits before running; without a permit it is a mistake. Any other value is checked when the call runs, and without a permit the program stops (§10.2).
- These names belong to Quill: a function can't be called `read_file`, `write_file`, `file_exists`, `env`, `json`, `fetch`, `post` or `send`.

### 8.14 JSON

```quill
booking = body as Booking
  on Invalid -> say "That isn't a booking."
say json(booking)
```

- `TEXT as KIND` reads JSON text as `KIND`, any kind a function can name (§8.6). It is a call that can fail with `Invalid`, so it needs `on Invalid` or `try` (§8.9). `as` follows a value, like `.` and `at`. When `TEXT` is itself a call that can fail, like `read_file(path) as Booking` or `query(...) as list of Booking`, the line fails with that call's failures too, and one `on` block or `try` handles them all.
- A JSON number or text such as `"500.00"` is read as money of the kind's currency, digit for digit. A `number` is read the same way, from a JSON number or from text such as `"2.5"`, so a number a database kept as exact text (§8.18) reads back. Numbers are never read through floating point; a number with an exponent, like `1e3`, is `Invalid`.
- An object is read as a record of a type: every field of the type must be there, except `maybe` fields, which may be `null` or left out and are then `missing`. Fields the type doesn't name are left out. Each field's range (§8.11) must hold, and a `whole number` must be whole. A JSON array is read as `list of KIND`.
- Anything else that doesn't fit is `Invalid`: text that isn't JSON, a value of another kind, a missing field, a value outside a range, or a `whole number` that isn't whole.
- `json(VALUE)` gives back the value as JSON text. Text becomes a string, numbers and money exact numbers, true/false booleans, lists arrays, records objects with their fields in order, a `found` value its value, and `missing` `null`.

### 8.15 Web requests: `bring http`

```quill
bring http
permit net "api.example.com"

answer = fetch("https://api.example.com/rates")
  on NetworkDown -> say "offline"
say answer.status
```

| Function | Sends |
|---|---|
| `fetch(url: text)` | a `GET` request |
| `post(url: text, body: text)` | a `POST` request with the header `Content-Type: application/json` |
| `send(method: text, url: text, body: text, headers: list of text)` | any of `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`; `""` is no body; each header is `"Name: value"` |

- Each needs `bring http` (§8.12) and a `permit net` (§8.13) covering the URL's host. A URL starts with `https://` or `http://`.
- Each gives back an answer: a record with `status`, a number, and `body`, text. Any answer the service gives is an answer, including statuses such as `404` and `500`.
- Each fails with `NetworkDown` when the service can't be reached, doesn't answer within 30 seconds, or sends a body that is cut off or larger than 10 MB.
- A redirect (`301`, `302`, `303`, and `307` or `308` for `GET` and `HEAD`) is followed at most 5 times; more is `NetworkDown`. `301` to `303` go on as `GET`, or `HEAD` for a `HEAD`, without the body. The new host needs a `permit net` too, or the program stops (§10.2). When the scheme, host or port changes, the program's own headers aren't sent on. `ask` (§8.16) follows no redirect: one is `ModelFailed`.
- A method or header that isn't valid stops the program (§10.2).

### 8.16 Asking a model: `bring ai`

```quill
bring ai
permit net "api.anthropic.com"
permit env "ANTHROPIC_API_KEY"

summary = ask "Summarize: {text}"
  on ModelFailed -> "none"
review = ask "Rate it: {text}" as Review
  on ModelFailed -> say "no answer"
  on Invalid -> say "an answer that broke Review's rules"
```

- `ask VALUE` sends the text `VALUE` to a model and gives back its answer as text. `ask VALUE as KIND` gives back the answer as `KIND`, any kind a function can name (§8.6). `VALUE` is everything up to `as` or the end of the value.
- `ask` is a call. It fails with `ModelFailed` when the model can't be reached, answers with an error, declines, or gives no text. `ask ... as KIND` also fails with `Invalid` when the answer doesn't fit `KIND` as `as` reads it (§8.14), including a `where` range.
- It needs `bring ai`, and a `permit env` for a key, which chooses the provider: `ANTHROPIC_API_KEY` asks Claude; otherwise `OPENAI_API_KEY` asks a service that speaks the OpenAI chat format. The service's host needs a `permit net`. For Claude, a program with no `permit net` at all is a mistake found before running.
- Settings read without a permit, because they only choose where the request goes: `QUILL_AI_MODEL` (the model; Claude's default is `claude-opus-5-5`, and an OpenAI-compatible service needs it), `ANTHROPIC_BASE_URL` and `OPENAI_BASE_URL` (the service's address). The request still needs a `permit net` for that address.
- With `as KIND`, the model is sent the kind as a JSON schema: each field is required, a `maybe` field may be `null`, a `whole number` is an integer, and a range is described in words. A kind that isn't a record is asked for as `{"value": ...}`.
- When Claude's own API declines a question for a model that offers it, Anthropic's recommended model answers instead.
- A key permitted but not set, or an OpenAI-compatible service with no `QUILL_AI_MODEL`, stops the program (§10.2).

### 8.17 A web service: `bring web`

```quill
bring web

route GET "/hello/{name}"
  respond 200, "Hello, {name}!"
```

```
route METHOD "PATH" NEWLINE INDENT { statement } DEDENT
respond STATUS "," VALUE [ "," HEADERS ]
allow "origin" TEXT
```

- A route is written at the top level of a program that brings `web`. `METHOD` is `GET`, `POST`, `PUT`, `PATCH` or `DELETE`. `PATH` starts with `/`; each `{NAME}` in it matches one part of a requested path and is a text value named `NAME` inside the route, with `%` escapes worked out.
- Inside a route, `request` is a record with `method`, `path`, `query` (after `?`, or `""`) and `body`, all text, and `headers`, a record whose fields are the request's headers. A header name is lowercase, with `-` written as `_` (`Authorization` is `request.headers.authorization`). Any field of `headers` is text. A route doesn't see values created outside it, like a function (§8.6).
- `query_param(request, name)` gives `maybe text`: the first matching parameter from `request.query`, URL-decoded (`+` and `%XX`), or `missing` when absent.
- `cookie(request, name)` gives `maybe text`: the value of the named cookie from the request's `Cookie` header(s), trimmed and with optional surrounding quotes removed, or `missing` when absent.
- `respond STATUS, VALUE` ends the route with its answer, as `return` ends a function. `respond STATUS, VALUE, HEADERS` also sends headers: `HEADERS` is a list of text, each `"Name: value"`. `STATUS` is a whole number from 100 through 599. Text is sent as `text/plain`; any other value as JSON (§8.14), as `application/json`. Every path through a route must reach `respond`, which may also stand after `on ... ->`. `return` in a route and `respond` outside one are mistakes.
- `allow origin "https://example.com"` at the top of a program that brings `web` lets that site call every route. The browser's `Origin` must match exactly, or the origin may be `*` for every site. Matching answers get `Access-Control-Allow-Origin`. An `OPTIONS` request with at least one `allow origin` is answered `204` with CORS headers, with no route. A brought file can't write `allow origin`.
- `Request`, `Response` and `Headers` are types the web module gives; a program can't write types with those names.
- `quill run` runs the program's top level, then answers requests on port `PORT` (8080 when the setting isn't set) until it is stopped. Many requests are answered at once, one per worker. The server starts `QUILL_WORKERS` workers, a whole number from 1 to 1024; when the setting isn't present it starts eight per available core, at least 32 and at most 256, and any other value stops `quill run` with a problem before it serves. The first line names the count, like `Serving 2 routes on http://localhost:8080 with 120 workers. Press Ctrl+C to stop.` A request that arrives while every worker is busy waits in a line that holds as many requests as there are workers; when the line is full, the request is answered `503` at once with the header `Retry-After: 1`, and the first such answer also prints a note naming a larger `QUILL_WORKERS`. A route may work for `QUILL_ROUTE_SECONDS` seconds, a whole number from 1 to 3600, or 30 when the setting isn't present; any other value stops `quill run` before it serves. Time spent inside `ask` (§8.16) or one of Quill's own functions (files, `fetch`, `post`, `send`, `query`, `change`) doesn't count. A route that works longer is stopped as a problem (§10.2) at the line it was running, and is answered `500`. A request runs the route whose method and path match. A path no route has is answered `404`; a path a route has with another method `405`. A body larger than 1 048 576 bytes is answered `413`. A request reaches a worker only once all of it has arrived; a body that takes more than 30 seconds is answered `408`, and a connection that sends no whole request head for 75 seconds is closed. A caller that receives nothing more of its answer for 30 seconds, or takes longer over all of it than 30 seconds plus one for each 8 192 bytes, is disconnected. At most 10 000 connections are open at once, and the bodies being held may take 256 MB together; past that, a request is answered `503`. A route that stops the program (§10.2) is answered `500`, its problem is shown where the server runs, and the server keeps answering. Each request prints one log line without the query, like `POST /orders 201 12ms`. When the chosen port is already in use, Quill stops and names a free port to try, like `PORT=49152`. `quill check` and `quill test` don't serve.
- Ctrl+C, or `SIGTERM` on macOS and Linux, stops the server: it takes no new connections, answers the requests it has for up to 30 seconds, prints `Stopped.` and exits with `0`. A second Ctrl+C or `SIGTERM` stops it at once.

### 8.18 A database: `bring db`

```quill
bring db
permit read "data"
permit write "data"

type Booking
  name: text
  paid: true/false

made = change("data/shop.db", "create table if not exists bookings (id integer primary key, name text, paid boolean)")
  on DatabaseFailed -> say "no database"
unpaid = query("data/shop.db", "select name, paid from bookings where paid = :paid", record paid = false) as list of Booking
  on DatabaseFailed -> say "no database"
  on Invalid -> say "a row that isn't a Booking"
```

| Function | Does | Gives back | Permit |
|---|---|---|---|
| `query(target: text, sql: text, values: record)` | runs one SQL statement that only reads | the rows as JSON text: an array with one object per row, a field per column | path: `permit read`; Postgres URL: `permit net` |
| `change(target: text, sql: text, values: record)` | runs one SQL statement that changes the database or its tables | how many rows it changed, a number | path: `permit write`; Postgres URL: `permit net` |

- Each needs `bring db` (§8.12). The first argument is where the data lives: a path counted from the program's folder uses **SQLite**; a URL that starts with `postgres://` or `postgresql://` (case of the scheme ignored) uses **PostgreSQL**. Each call opens the target and closes it again.
- **SQLite.** A path needs `permit read` for `query` and `permit write` for `change` (§8.13). SQL that opens or writes another file, with `attach` or `vacuum into`, is a mistake. `change` makes the file, and its folders, when they don't exist.
- **PostgreSQL.** The URL's host needs `permit net`. Connections are kept and used again: at most 20 to one URL, closed after 5 minutes without use. A call that finds all of them busy waits up to 5 seconds, then is `DatabaseFailed`, as is a server that takes more than 10 seconds to accept a connection (unless the URL sets `connect_timeout`). A connection whose session was changed, by any statement but `select`, `with`, `insert`, `update`, `delete` and `values`, is not used again. `::` in the SQL is a cast, not a value. When the URL is read with `env` (§8.13), that setting needs `permit env`. A literal URL in the call is checked for `permit net` before running. `sslmode=disable` selects no TLS; otherwise Quill prefers TLS and falls back when the mode allows.
- `values` is a record. Each `:NAME` in the SQL is filled with the field `NAME` of `values`, bound by the database and never written into the SQL text. Fields the SQL doesn't name are ignored. `values` may be left out when the SQL has no `:NAME`. A `?`, `@NAME` or `$NAME` placeholder is a mistake. For PostgreSQL, Quill rewrites each `:NAME` to a positional parameter before sending the SQL.
- Values are stored as: text as text; a whole number as an integer; any other number, and money, as exact text (`"0.10"`, `"1500.50"`, money with every digit of its smallest unit); `true`/`false` as a boolean (SQLite stores `1`/`0`); `missing` as `null`; a `found` value as its value. A list or record is a mistake.
- Rows are read as: an integer as a JSON number; a real as a JSON number; text as a JSON string; `null` as `null`; a boolean as `true`/`false` (SQLite: `1` and `0` in a column whose declared type contains `bool`); a PostgreSQL `numeric` as exact text. Binary data is a mistake. Read the text with `as` (§8.14), which reads money and numbers from exact text, so `query(...) as list of Booking` checks every row.
- Both fail with `DatabaseFailed` for what a correct program can meet while it runs: the file doesn't exist (for SQLite `query`) or can't be opened, made or written; a PostgreSQL server can't be reached or refuses the connection; a lock or conflict lasts too long; the store isn't a database or is damaged; a row breaks a constraint of the table, such as `primary key`, `unique`, `not null` or `check`.
- **Transactions.** `transaction TARGET`, then the indented lines, then an optional `on DatabaseFailed -> STATEMENT` at the same column as `transaction`. The lines run on one connection that is opened at `transaction` and closed at its end. When the last line finishes, the changes are kept (`COMMIT`). When any `query` or `change` in the lines fails with `DatabaseFailed`, or the commit fails, every change in the block is undone (`ROLLBACK`), and the `on DatabaseFailed` line runs. That line is required, and it stops the program at the top level, or leaves the function, as any `on` does. The target is written in quotes or as a value of text, and each `query` or `change` inside names the same path or URL; a different one is a mistake. Each call inside keeps its own permit check. Inside a transaction, `return`, `respond`, `fail`, `fn`, `route`, `type`, `bring`, `permit`, `allow` and another `transaction` are mistakes, and a database call takes no `on` of its own: a `DatabaseFailed` inside the lines goes to the line after the block. That holds for a call anywhere in a line, such as `set saved = saved + change(...)`: the line stops at the failed call. Values created inside the lines exist only inside them (§8.3.1). Values that `set` changes keep their new values after a rollback; only the database is undone. A transaction can't begin in the playground, because the playground has no database.
- These stop the program (§10.2) with the database's own words: SQL that can't be prepared (a syntax error, a table or column that doesn't exist), more than one statement, empty SQL, `query` given SQL that changes the database, a `:NAME` with no field in `values`, `values` that aren't a record, a value that can't be stored, and a PostgreSQL URL that isn't valid. `values` written in the call whose kind isn't a record is found before running.
- `query` and `change` exist only in a program that brings `db`. Elsewhere they are ordinary names.

### 8.19 Dates and times

```quill
show = time "2026-12-05 20:00" in "Asia/Dubai"
say days between today and show.date
say show - 2 hours
say now in "Europe/London"
```

```
"today" [ "in" VALUE ]
"now" [ "in" VALUE ]
"date" TEXT
"time" TEXT [ "in" VALUE ]
VALUE UNIT
UNIT "between" VALUE "and" VALUE
VALUE "in" VALUE
UNIT = second(s) | minute(s) | hour(s) | day(s) | week(s) | month(s) | year(s)
```

- A **date** is a day of the proleptic Gregorian calendar, from the year -9999 to 9999, with no time of day and no zone. A **time** is a moment, to the nanosecond, with the time zone it is shown in. A **duration** is a whole count, positive or negative, of one unit.
- `today` is the date now in UTC, and `today in ZONE` the date now in `ZONE`. `now` is the time now, shown in UTC; `now in ZONE` is shown in `ZONE`. `today` and `now` are reserved words (§3.2).
- `ZONE` is text naming a zone of the IANA time zone database, which is built into Quill: `"Asia/Dubai"`, `"Europe/London"`, `"UTC"`. A zone written in the code that Quill doesn't know is a mistake found before running, with the closest name suggested; one known only while running stops the program (§10.2).
- `date TEXT` reads `YYYY-MM-DD`. `time TEXT` reads `YYYY-MM-DD HH:MM` or `YYYY-MM-DD HH:MM:SS` (a `T` may stand for the space) as a clock reading in UTC, or in `ZONE` with `in ZONE`. A clock reading that happens twice when clocks go back is the earlier moment; one that is skipped when clocks go forward is moved forward by the gap. Without `in`, `TEXT` may also carry an offset (`2026-12-04T18:30:00+04:00`, or `Z`), and is then that moment shown in UTC, or a zone (`2026-12-04T18:30:00+04:00[Asia/Dubai]`), and is then shown in that zone. Text written in the code that can't be read is a mistake found before running; text known only while running stops the program. `date` and `time` are words only before text, and stay free as names.
- `VALUE UNIT`, where `VALUE` is a whole number, is a duration. A number that isn't whole is a mistake. Unit words are words only right after a value, or before `between`, and stay free as names.
- `DATE + DURATION`, `DURATION + DATE` and `DATE - DURATION` give a date; the duration's unit is days, weeks, months or years, and other units are a mistake. The same with a time give a time, in the same zone. Months and years move on the calendar and keep the day, which becomes the month's last day when the month is shorter (`2026-01-31` + `1 month` is `2026-02-28`). Days and weeks on a time move the clock reading by calendar days in the time's zone; hours, minutes and seconds move the moment by exact amounts. Going past the calendar's range stops the program. Subtracting two dates or two times is a mistake; the suggestion counts with `between`. Any other calculation with a date, time or duration is a mistake.
- `UNIT between A and B` is a number: the whole units from `A` to `B`, negative when `B` is earlier, with any part left out. For two dates, `UNIT` is days. For two times, it is days (of 24 hours), hours, minutes or seconds, counted between the moments. Months and years are a mistake, since their length varies.
- `TIME in ZONE` is the same moment, shown in `ZONE`. `in` on a date is a mistake. Inside `replace OLD with NEW in TEXT`, the `in` belongs to `replace`.
- Fields: a date has `year`, `month` (1 to 12) and `day` (1 to 31), numbers, and `weekday`, text from `"Monday"` to `"Sunday"`. A time has those, read in its zone, and `hour` (0 to 23), `minute`, `second`, numbers, `date`, a date, and `zone`, text such as `"Asia/Dubai"`. Any other field is a mistake, with the closest name suggested.
- `==` and `!=` compare two dates as days, two times as moments (`time "2026-12-04 14:00" in "Asia/Dubai" == time "2026-12-04 10:00"` is `true`), and two durations by count and unit. `<`, `<=`, `>` and `>=` order two dates or two times, and `sorted by` puts them in order, earliest first. Comparing a date with a time is a mistake.
- `date` and `time` are kinds for parameters, results and fields (§8.6, §8.11). In JSON (§8.14) a date is the text `"2026-12-04"`; a time is written with its offset, `"2026-12-04T18:30:00+04:00"`, and is read from text with an offset or `Z` (shown in UTC) or with a zone in brackets (shown in that zone). `TEXT as date` and `TEXT as time` also read plain text without JSON's quotes. A duration is written as text, like `"3 days"`, and can't be read. In a database (§8.18) dates and times are saved as that same text, and a duration is a mistake.
- `QUILL_NOW`, when set, is the moment `today` and `now` read, written with an offset like `2026-12-04T10:00:00Z`; it is for tests. A value that can't be read stops the program.

### 8.20 Square roots and angles: `bring math`

| Function | Gives |
|---|---|
| `sqrt(n: number)` | the square root of `n`; `n` below zero stops the program |
| `sin(angle: number)`, `cos(angle: number)`, `tan(angle: number)` | the sine, cosine, tangent of `angle`, in radians |
| `asin(n: number)`, `acos(n: number)` | the angle in radians whose sine or cosine is `n`; `n` outside -1 through 1 stops the program |
| `atan2(y: number, x: number)` | the angle in radians from the positive x axis to the point (`x`, `y`), from -π through π |
| `radians(degrees: number)` | `degrees` in radians |

- Each needs `bring math` (§8.12), and gives a number. They exist only in a program that brings `math`.
- The answer is worked out in 64-bit floating point and given as a Quill number rounded half to even to 15 digits after the point, without trailing zeros: `sqrt(2)` is `1.414213562373095`, `sqrt(16)` is `4`, and `cos(radians(90))` is `0`. An answer too large for a Quill number stops the program.

### 8.21 Passwords: `bring passwords`

| Function | Gives |
|---|---|
| `hash_password(password: text)` | text to store in place of `password` |
| `check_password(password: text, stored: text)` | `true` when `password` is the one `stored` was made from, otherwise `false` |

- Each needs `bring passwords` (§8.12). They exist only in a program that brings `passwords`.
- `hash_password` uses Argon2id, version 19, with 19 456 KiB of memory, 2 passes and 1 lane, and a new random 16-byte salt for each call. The text is in the PHC string format, like `$argon2id$v=19$m=19456,t=2,p=1$SALT$HASH`, and never holds the password. The same password gives different text on each call.
- `check_password` reads the settings from `stored`, so it also checks text made with other Argon2 settings. `stored` that isn't Argon2 text in the PHC format stops the program (§10.2), with a problem that doesn't repeat `stored`. The comparison takes the same time however much of the password is right.

### 8.22 Sessions: `bring sessions`

| Form | Gives |
|---|---|
| `issue_token()` | text: 64 lowercase hex letters from 32 random bytes |
| `bearer of request` | `maybe text`: the token after `Authorization: Bearer `, or `missing` |

- Each needs `bring sessions` (§8.12). They exist only in a program that brings `sessions`.
- `issue_token` reads from the host's random source. Each call is different. Store `hash` of the token (§5.2.2), not the token itself.
- `bearer of request` needs the request a route gets (§8.17). The header name is read as `authorization` (§8.17). A header that is absent, empty after `Bearer `, contains spaces in the token, or does not start with `Bearer ` (with a space) is `missing`. `bearer` is a word only before `of`, so it stays free as a name.

## 9. Tests: `check` and doc examples

### 9.1 `check`

```quill
check total == 37.80
check visits >= 1
```

A `check` compares two values with any comparison from §6.2. When it is true, nothing happens. When it is false, the program stops and Quill says what each side was:

```
This check failed.
One side is 37.75 and the other is 37.80.
```

Both sides of a `check` are calculations. A `check` can't use `and`, `or` or `not` directly: use two checks instead.

```quill
check charge(0 USD) fails Declined
check charge(900 USD) fails TooLarge "900 USD is over the limit"
```

- `check CALL fails NAME` passes when `CALL` fails with `NAME`. `CALL` is one call (§8.6), reading with `as` or `ask` included, in parentheses or not. It needs no `on` and no `try`; a call inside its parentheses handles its own failures.
- `check CALL fails NAME TEXT` also needs the failure's reason (§8.9) to be exactly `TEXT`, a calculation that gives text.
- When the call gives a value back, finishes, fails with another name, or gives another reason, the check fails and says which.
- These are mistakes found before running: a left side that isn't a call, a call that can't fail, a `NAME` the call doesn't fail with, a `TEXT` that isn't text, and `fails DatabaseFailed` inside a `transaction`.
- A broken `require`, `ensure` or `where` (§8.10) is not a failure. It stops the program.

### 9.2 `--- example:`

```quill
--- example: 0.1 + 0.2 == 0.3
```

A doc example is a `check` written inside documentation, in either form of §9.1. It runs exactly like `check`, so examples in documentation can't drift out of date.

An example runs where it is written, with one exception: examples directly above a `fn` (with only comments and blank lines between) document that function, and run just after the function is written, so they can call it. When an example fails, Quill points at the line where it was written.

```quill
--- example: with_vat(100 USD) == 105 USD
fn with_vat(price: USD) -> USD
  return price * 1.05
```

### 9.3 Running tests

`check` lines run whenever the program runs. `quill test` (§11) runs every file in a folder that contains tests.

## 10. When Quill finds mistakes

Problems are written to standard error. When it is a terminal and the setting `NO_COLOR` isn't set, the word `Problem` and the `^` marker are red and `Did you mean:` is green; the text is otherwise the same.

### 10.1 Before running

Quill reads the whole program and checks it before running anything. If there are mistakes, it reports **all of them** and runs nothing. It finds:

- text it can't read: text that never ends, unknown escapes, unknown characters, indentation that doesn't line up
- lines that aren't valid statements
- names that don't exist, are used before they are created, or are created twice
- `set` on a value that isn't marked `var`, or that changes its kind
- operations on the wrong kinds of values, like `price + "5"`
- division by a written `0`
- `when` conditions that aren't true/false
- `require`, `ensure` and `where` that break the rules in §8.10, and a written value passed outside a parameter's `where` range
- a written number that isn't whole, like `1.5`, where a `whole number` is named (§8.6)
- a call that can fail with no `on` and no `try` (§8.9), and a `check ... fails` that can't pass (§9.1)
- a call made of written values, or names for them that never change, that breaks a `require`, `ensure` or `where` (§8.10). These are looked for once the program has no other mistakes
- a `for` range whose ends aren't numbers, a `for` that doesn't walk a list, or `set` on the loop's own name
- a list whose items aren't the same kind, a list position that isn't a whole number from 1, or a record field that isn't there

**Limits.** Values and blocks may be 64 deep inside each other, and one value may have 500 steps on top of each other, like the `+` in `1 + 1 + ...`. Items side by side, like those of a list, don't add up. Past either limit, Quill reports a mistake at the place.

### 10.2 While running

A few mistakes can only be found while running. When one happens, the program stops, and the lines before it have already run:

- dividing by a value that turns out to be zero
- a calculation whose result is too big for a number (§4.1)
- a `check` or `--- example:` that is false
- a `require` or `ensure` that is false, or a value outside a parameter's `where` range, in a call that couldn't be tried before running (§8.10)
- a value that isn't whole where a `whole number` is named (§8.6)
- a list position past the end, or a position in an empty list
- an `average` of a list with no amount in it, or in that field (§5.6)
- a `split` separator or a `replace` old text that is empty (§5.2.1)
- a `random` range whose ends aren't whole numbers, go the wrong way, or are too wide; `pick from` an empty list; or a `seed` that isn't a whole number (§5.2.2)
- a file, host or setting that no permit covers (§8.13), also a host that a service sends the request on to (§8.15)
- a call made while 10,000 calls are already waiting for their answers, as when a function calls itself without an end (§8.6)

### 10.3 How mistakes are reported

Every problem is reported the same way: where it is, what went wrong, why, and, when Quill can tell, what you probably meant:

```
Problem on line 2 of shop.quill:

    total = price + "5"
                    ^^^
You're adding Number (price) to Text ("5").
Quill won't guess which one you meant.

Did you mean:  total = price + 5
```

**Words from other languages.** A line that starts with a word such as `if`, `while`, `let`, `def`, `import`, `print` or `class` and can't be read as Quill gets a problem that names Quill's own way. So do `x += 1` and `x++`, `null`, `nil`, `None` and `undefined`, `True` and `False`, a comment with `#` or `//`, and a `{` or `:` that ends a line. None of these words is reserved: a value, a parameter or a function may have such a name. A suggestion is left out when Quill can't tell what was meant.

Integer remainder overflow produces an arithmetic diagnostic rather than a host panic.

Quill never crashes on a mistake in a program. If it ever does, that is a bug in Quill.

## 11. The `quill` tool

| Command | What it does |
|---|---|
| `quill run FILE.quill` | Check the program, then run it |
| `quill FILE.quill` | Same as `quill run` |
| `quill check FILE.quill` | Check for mistakes without running anything |
| `quill format FILE.quill` | Rewrite the file in the standard layout: one space between the parts of a line, none inside brackets or around `.` and `..`; blocks moved in by 2 spaces; at most one blank line in a row, and none at the start or the end; no space at the end of a line; a new line at the end of the file. Text, comments and the order of lines don't change, except that `--note` becomes `-- note`. A comment after code keeps its column when it can, and a comment on its own line moves in with the code below it. Whether a name touches the `(` after it stays as written, because `hash(x)` and `hash (x)` differ. Indentation by another width, or by tabs, is repaired when it shows clearly where each block ends. The result is read again before it is saved: a file that Quill can't read, or that would mean something else, is reported and left alone |
| `quill format FOLDER` | The same for every `.quill` file in `FOLDER` and its subfolders. Folders starting with `.`, and `target`, are skipped |
| `quill lsp` | Speak the Language Server Protocol on standard input and output. Report the same mistakes as `quill check`, so an editor can underline them. Answer a formatting request with the layout `quill format` gives, or with no change for a file Quill can't read. Answer a hover request with the kind of the name there and the line that made it, and a definition request with the place where it was made, also in a brought file. A name in a file Quill can't read gets no answer. Do not run the program. |
| `quill test FILE.quill` | Run the selected file, including files with no checks. Missing files and non-`.quill` paths are errors. |
| `quill test` | Run every `.quill` file in this folder and its subfolders that contains a `check` or `--- example:`, and report how many passed. Folders starting with `.`, and `target`, are skipped. |
| `quill test FOLDER` | The same as `quill test`, for the files in `FOLDER` and its subfolders. |
| `quill explain FILE.quill:N` | Show how Quill read line N: what each part means, its kind, where names were created, and a mistake on that line found before running (§10.1). A contract broken by a call tried before running (§8.10) shows on the contract's line and on the call's |
| `quill new NAME [TEMPLATE]` | Create a folder `NAME` from a template: its program, a `README.md` about it, and `QUILL.md`, a short tour of the language. With no template, shows a menu of every template to choose from with the arrow keys (Esc creates nothing), or makes `starter` when there's no terminal. The templates are `app`, which puts the others' ideas together; `learn` and `starter`; `backend`, `integration` and `webhook`; `ai` and `ai-backend`; `finance` and `banking`; `automation` and `library`. An unknown template is a mistake that names the closest one. `NAME` must not exist yet. |
| `quill tokens FILE.quill` | Show the pieces Quill read the file as, with their line and column |
| `quill update [VERSION]` | Install a release of Quill. With no version, shows a menu of every release to choose from with the arrow keys (or installs the latest when there's no terminal). `VERSION` is a version like `0.2.0`, or `latest`. Works for copies installed with the installer; a copy built from source explains how to update it with `cargo`. `quill upgrade` is another name for this command. |
| `quill help` | Show help |
| `quill version` | Show the version |

Test reports count successful assertions actually executed, including doc examples, function calls and each loop iteration. Unexecuted assertions do not count. A failing file stops at its first failure; its earlier passes remain in the summary. Project testing continues with other files.

`quill` exits with code `0` on success and `1` when it reports a problem.

**Update check.** At most once a day, `quill` asks GitHub for the latest release, in a separate background process so commands are never slowed down, and remembers the answer in `~/.quill/update-check`. When a newer version exists, commands end with a one-line notice on standard error. Quill never updates itself. The check is skipped when standard error isn't a terminal, when the `CI` environment variable is set, when `curl` isn't available, and whenever `QUILL_NO_UPDATE_CHECK` is set.

**Playground.** <https://ngwangshalom.github.io/Quill/play/> runs a program in the browser with the same pipeline as `quill run`. It refuses a program longer than 100,000 characters. It stops a run after 2,000,000 steps, or after the program has said 64 KB, and reports that as a problem. Lines already said stay on the page. `quill run` has neither limit. Files, the network, a database, and web routes are not available there; a program that asks for them is told to run with `quill` on a computer.

## 12. Planned, not yet implemented

The README describes these features. They are part of Quill's design but not of this version of the language. Using them today is a mistake.

| Feature | README section |
|---|---|
| `require` and `ensure` proven before running for every value, not only in calls Quill can try (static verification) | Contracts |

## 13. Grammar summary

This grammar describes the shape of programs. The rules above add the meaning and the mistakes Quill checks for. `NEWLINE`, `INDENT` and `DEDENT` come from §2.

```
program     = { statement | NEWLINE } ;

statement   = say | create | change | check | when | match | for | function | type | bring | permit | allow | seed | route | return | call | fail | transaction ;
transaction = "transaction" value NEWLINE INDENT { fn_body NEWLINE } DEDENT [ "on" "DatabaseFailed" "->" statement NEWLINE ] ;
seed        = "seed" value ;
type        = "type" NAME ( NEWLINE INDENT field_kind NEWLINE { field_kind NEWLINE } DEDENT
                          | "is" "one" "of" NAME { "," NAME } ) ;
say         = "say" value ;
create      = [ "var" ] NAME "=" value ;
change      = "set" NAME { "." FIELD | "at" sum } "=" value
            | "add" value "to" NAME { "." FIELD | "at" sum } ;
check       = ( "check" | "--- example:" ) ( sum COMPARE sum | call "fails" NAME [ sum ] ) ;
when        = "when" NEWLINE INDENT case { case } DEDENT ;
case        = ( value | "else" ) "->" ( case_body NEWLINE | block ) ;
block       = NEWLINE INDENT block_line { block_line } DEDENT ;   (values created here stay inside)
block_line  = fn_body NEWLINE ;
when_value  = "when" NEWLINE INDENT value_case { value_case } DEDENT ;   (the last case is else)
            | "when" value NEWLINE INDENT value_catch { value_catch } DEDENT ;
value_catch = ( "found" NAME | "missing" | NAME { "," NAME } | "else" ) "->" value NEWLINE ;
value_case  = ( value | "else" ) "->" value NEWLINE ;
handler     = "on" NAME [ NAME ] "->" ( statement | value ) NEWLINE ;
case_body   = say | change | check | when | for ;
for         = "for" NAME "in" ( value ".." value | value ) NEWLINE INDENT { for_body } DEDENT ;
for_body    = fn_body ;   (values created here last for one pass)
function    = "fn" NAME "(" [ parameter { "," parameter } ] ")" [ "->" kind ] NEWLINE INDENT { header } { fn_body } DEDENT ;
header      = ( "fails" NAME { "," NAME } | "require" value | "ensure" value ) NEWLINE ;
parameter   = NAME ":" kind [ "where" bound ".." bound ] ;
field_kind  = FIELD ":" kind [ "where" bound ".." bound ] ;
bound       = [ "-" ] NUMBER [ CURRENCY ] ;
kind        = "text" | "number" | "whole" "number" | "true/false" | "date" | "time" | CURRENCY | TYPE | "maybe" kind | "list" "of" kind ;
match       = "when" value NEWLINE INDENT catch { catch } DEDENT ;
catch       = ( "found" NAME | "missing" | NAME { "," NAME } | "else" ) "->" ( statement NEWLINE | block ) ;
fail        = "fail" NAME [ value ] ;
CURRENCY    = three capital letters ;
fn_body     = say | create | change | check | when | for | seed | return ;
return      = "return" [ value ] ;
call        = NAME "(" [ value { "," value } ] ")" ;

value       = or [ "with" field { "," field } ] { shaping } ;
shaping     = "where" or | "sorted" [ "by" ( [ "highest" | "lowest" ] FIELD | "highest" | "lowest" ) ] ;
or          = and { "or" and } ;
and         = not { "and" not } ;
not         = "not" not | comparison ;
comparison  = sum [ COMPARE sum | ( "contains" | "starts" "with" | "ends" "with" ) sum ] ;
sum         = product { ( "+" | "-" ) product } ;
product     = negative { ( "*" | "/" | "%" ) negative | "%" "of" negative } ;
negative    = "-" negative | atom { "." FIELD | "at" sum | UNIT | "in" atom } ;
atom        = TEXT | NUMBER | "true" | "false" | NAME | call | "(" value ")" | list | record | typed | ask | total | count | first | average | text_tool | chance_tool | clock | when_value | money ;
money       = "round" [ "up" | "down" | "half" "up" ] sum [ "to" ( "cents" | negative "places" ) ]
            | "split" sum ( "into" | "by" ) sum
            | "convert" sum "to" CURRENCY "at" negative ;
clock       = ( "today" | "now" ) [ "in" atom ]
            | "date" TEXT
            | "time" TEXT [ "in" atom ]
            | UNIT "between" sum "and" sum ;
chance_tool = "random" sum ".." sum
            | "pick" "from" sum
            | "hash" sum ;
typed       = TYPE ( field { "," field } | NEWLINE INDENT field { field } DEDENT ) ;
ask         = "get" FIELD { "," FIELD } "of" negative { shaping } | "get" FIELD "with" FIELD "in" negative ;
total       = "sum" FIELD "of" negative { shaping } [ "by" FIELD ]
            | "sum" "of" negative { shaping } ;
count       = "count" "of" negative { shaping } [ "by" FIELD ] ;
first       = "first" "of" negative { shaping } ;
average     = "average" FIELD "of" negative { shaping } [ "by" FIELD ]
            | "average" "of" negative { shaping } ;
text_tool   = ( "trim" | "uppercase" | "lowercase" ) negative
            | "length" "of" negative
            | "join" negative "with" negative
            | "replace" negative "with" negative "in" negative ;
list        = "list" ( "of" ( "text" | "number" | "true/false" ) | sum { "," sum } ) ;
record      = "record" ( NEWLINE INDENT field { field } DEDENT | field { "," field } ) ;
field       = FIELD "=" value ;

COMPARE     = "==" | "!=" | "<" | "<=" | ">" | ">=" ;
UNIT        = "second" | "seconds" | "minute" | "minutes" | "hour" | "hours" | "day" | "days"
            | "week" | "weeks" | "month" | "months" | "year" | "years" ;
TEXT        = '"' { character | escape | "{" value "}" } '"'
            | '"""' { character | escape | "{" value "}" } '"""' ;
NUMBER      = digit { digit } [ "." digit { digit } ] ;
NAME        = ( letter | "_" ) { letter | digit | "_" } ;   (not a reserved word)
FIELD       = NAME | any reserved word (§3.2) ;
```
