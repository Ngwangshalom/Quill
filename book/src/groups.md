# Lists and records

Sometimes one value is really several. A person's hobbies are a **list**: values in order, all of the same kind. An address is a **record**: named fields kept together. Quill uses those two words, so the code says what it is.

## A list

Write `list`, then the items, separated by commas:

```quill
hobbies = list "coding", "reading", "traveling"
say hobbies
say hobbies at 1
```

```output
coding, reading, traveling
coding
```

- Every item is the same kind. A list of text stays a list of text.
- `at` picks one item. Lists count from 1, so `hobbies at 1` is `"coding"` and `hobbies at 3` is `"traveling"`.
- An empty list says its kind, because there is no item to learn it from: `list of text`, `list of number`, or `list of true/false`.

[Where `of` and `at` are used](#where-of-and-at-are-used) says when each word is required.

A list of numbers works the same way: `prices = list 12.50, 4, 8.25`.

Mixing kinds is a mistake:

```quill,error
hobbies = list "coding", 2
```

```output
Problem on line 1 of example.quill:

    hobbies = list "coding", 2
                             ^
Every item in a list has to be the same kind.
This list holds Text, but 2 is Number.
```

Square brackets are a mistake too. Quill's name for this is `list`:

```quill,error
hobbies = ["coding", "reading"]
```

```output
Problem on line 1 of example.quill:

    hobbies = ["coding", "reading"]
              ^
Quill writes a list with the word list, not with square brackets.
A list is values of one kind, in order: list "coding", "reading".

Did you mean:  list "coding", "reading"
```

## Where `of` and `at` are used

`of` and `at` are reserved words, so they can't be names. Each one has a single job, and in that job it is required.

### `at` picks one item

Write the list, then `at`, then the position. The position is a whole number, and `1` is the first item:

```quill
hobbies = list "coding", "reading", "traveling"
say hobbies at 2
```

```output
reading
```

Use `at` whenever you want one item by its place. To change that one item, the list has to be a `var`, and `at` stays in the `set`:

```quill
var hobbies = list "coding", "reading"
set hobbies at 2 = "writing"
say hobbies at 2
```

```output
writing
```

`at` is for one position. Walking every item is `for hobby in hobbies`, which uses `in`. A field of a record is a dot: `address.city`. Replacing the whole list is `set hobbies = list "cooking"`, with no `at`.

### `of` names an empty list

A list that already has items leaves `of` out. The items show the kind: `list "coding", "reading"` is a list of text.

An empty list has no items to learn from, so `of` is required. The kind after it is `text`, `number`, or `true/false`:

```quill
waiting = list of text
prices = list of number
flags = list of true/false
say waiting
say prices
say flags
```

```output
an empty list
an empty list
an empty list
```

A `list` with nothing after it is a mistake. Quill needs the items, or `of` and a kind:

```quill,error
waiting = list
```

```output
Problem on line 1 of example.quill:

    waiting = list
              ^^^^
list needs its items after it, separated by commas.
An empty list names its kind: list of text, list of number, or list of true/false.

Did you mean:  list "coding", "reading"
```

## Walking a list

`for` can walk a list, once for each item. The name holds the item, and it exists only under the `for`:

```quill
hobbies = list "coding", "reading", "traveling"

for hobby in hobbies
  say hobby
```

```output
coding
reading
traveling
```

The list itself is not changed. To keep a total, create a `var` before the loop, the same way a counting loop does.

## Text and lists: split, join, contains

`split TEXT by SEPARATOR` cuts text into a list of texts, at each separator. It is how a line from a file or a form becomes pieces you can use:

```quill
line = "Amina,80,paid"
parts = split line by ","

say parts at 1
say parts at 2
say count of parts
```

```output
Amina
80
3
```

The separator is left out of the pieces. Two separators side by side give an empty piece between them, so `split "a,,b" by ","` has three pieces: `"a"`, `""`, and `"b"`.

`join LIST with SEPARATOR` goes the other way. It puts the items of a list into one text, with the separator between them:

```quill
hobbies = list "coding", "reading", "traveling"
prices = list 3, 12.50, 7

say join hobbies with " and "
say join prices with " | "
```

```output
coding and reading and traveling
3 | 12.50 | 7
```

A list of numbers or money joins too. Each item is shown the way `say` shows it.

`contains` works on a list as well as on text. It is `true` when the item is in the list:

```quill
hobbies = list "coding", "reading"
say hobbies contains "coding"
say hobbies contains "chess"
```

```output
true
false
```

The item has to be the same kind as the list's items, so `hobbies contains 5` is a mistake.

`split` works on money too, where it shares an amount out without losing a cent. That is in [Money](money.md). For text, `split` always takes `by` and the text between the pieces.

## A record

A record is a group of named fields. Put `record` on its own line, then each field underneath, indented by exactly 2 spaces. A field is a name, then `=`, then a value:

```quill
address = record
  street = "123 Main St"
  city = "Anytown"
  state = "CA"
  zip = "12345"

say address.city
```

```output
Anytown
```

A dot reads one field: `address.city` is `"Anytown"`. `say address` shows every field:

```quill
address = record
  street = "123 Main St"
  city = "Anytown"

say address
```

```output
street: 123 Main St
city: Anytown
```

Inside text, a record stays on one line: `say "Send it to {address}"` shows `Send it to street: 123 Main St, city: Anytown`. A record inside another record, or inside a list in text, is put in brackets so its fields don't run into the fields around it.

A short record can sit on one line: `address = record city = "Anytown", state = "CA"`. Braces are not how Quill writes a record. The word is `record`.

Fields can be different kinds. `city` can be text while another field is a number. Two records are the same kind when they have the same field names and each field has the same kind. The order you write the fields does not matter for that.

A field can hold a list. A list takes every item after its commas, so when more fields follow it on the same line, put the list in brackets:

```quill
amina = record name = "Amina", hobbies = (list "coding", "reading"), age = 24
say amina.hobbies
say amina.age
```

```output
coding, reading
24
```

Without the brackets, `age` would be read as one more hobby. Quill stops and says so:

```quill,error
amina = record name = "Amina", hobbies = list "coding", "reading", age = 24
```

```output
Problem on line 1 of example.quill:

    amina = record name = "Amina", hobbies = list "coding", "reading", age = 24
                                                                       ^^^
list "coding", "reading", age = ... reads age as one more item of the list, so the list doesn't end where the field age begins.
Put the list in brackets, so the comma after it starts the next field.

Did you mean:  (list "coding", "reading"), age =
```

A list as the last field needs no brackets, and neither does a record written with one field on each line.

## When a value wraps another

One school is a record. The fields belong to that one school, so `sum` reads them directly:

```quill
school = record name = "Harvard", fees = 10000
say sum fees of school
```

```output
10000
```

A list wraps several records when they are the same kind of thing and one line should read all of them:

```quill
harvard = record name = "Harvard", fees = 10000
oxford = record name = "Oxford", fees = 12000
schools = list harvard, oxford
say sum fees of schools
```

```output
22000
```

`schools` exists so the two fees can be added together. One school has no list around it.

A record wraps a list when one thing owns many items:

```quill
up = record place = "Up Station"
old = record place = "Old Town"
desk = record bookings = list up, old
say get place of desk.bookings
```

```output
Up Station, Old Town
```

`desk` is one desk. `bookings` is the list it owns. `get place of desk.bookings` reads a field from that list.

## Changing one piece

The whole list or record has to be marked `var`. Then `set` can replace one item or one field:

```quill
var hobbies = list "coding", "reading"
set hobbies at 2 = "writing"
say hobbies

var address = record city = "Anytown"
set address.city = "Springfield"
say address.city
```

```output
coding, writing
Springfield
```

`set hobbies = list "cooking"` replaces the whole list. The new list still has to be a list of the same kind.

A record that isn't marked `var` stays as it was written. Change it by writing `var` where it is created, then `set` the field.

## Growing a list

A list can get longer. `add` puts one item at the end of a list, and the list has to be marked `var`, the same as for `set`:

```quill
var guests = list "Amina"
add "Kofi" to guests
add "Sola" to guests
say guests
say count of guests
```

```output
Amina, Kofi, Sola
3
```

This is how a `for` collects what it finds. Start with an empty list, say what kind of item it holds, and `add` to it on each pass:

```quill
prices = list 12, 45, 8, 60
var big = list of number
for price in prices
  when
    price > 20 -> add price to big
say big
```

```output
45, 60
```

`+` joins two lists into one, in order. The two lists are left as they were:

```quill
morning = list "Amina", "Kofi"
evening = list "Sola"
everyone = morning + evening
say everyone
say morning
```

```output
Amina, Kofi, Sola
Amina, Kofi
```

`add` also reaches a list inside a record: `add "b" to shop.items`.

### Common mistakes

A list that isn't marked `var` can't grow:

```quill,error
guests = list "Amina"
add "Kofi" to guests
```

```output
Problem on line 2 of example.quill:

    add "Kofi" to guests
                  ^^^^^^
guests can't change, because it isn't marked var.
It was created on line 1 as a value that stays the same. To let it change, write line 1 as:

    var guests = list "Amina"
```

Every item of a list is one kind, so a number can't go in a list of text:

```quill,error
var guests = list "Amina"
add 7 to guests
```

```output
Problem on line 2 of example.quill:

    add 7 to guests
        ^
guests is a list of Text, so 7 can't go in it: it is a Number.
Every item of a list has the same kind.
```

`+` joins two lists, not a list and one item. Make the item a list of one, or use `add`:

```quill,error
var guests = list "Amina"
set guests = guests + "Kofi"
```

```output
Problem on line 2 of example.quill:

    set guests = guests + "Kofi"
                          ^^^^^^
"Kofi" is one item, and + joins two lists.
Make it a list of one, or put it in with add "Kofi" to guests.

Did you mean:  set guests = guests + list "Kofi"
```

A list written out takes everything after `list` as its items, so joining two written lists needs brackets around each one. Without them, Quill says so:

```quill,error
everyone = list "Amina", "Kofi" + list "Sola"
```

```output
Problem on line 1 of example.quill:

    everyone = list "Amina", "Kofi" + list "Sola"
                                    ^
list "Amina", "Kofi" + list "Sola" reads as one list, whose last item is "Kofi" + list "Sola".
To join two lists, put each one in brackets, or give each a name first.

Did you mean:  (list "Amina", "Kofi") + (list "Sola")
```

Giving each list a name first, as above, is usually easiest to read.

## A copy with changes: with

Often you want a record that is the same as another, except for one or two fields. Write the record, `with`, and the changes, each a field's name, `=`, and its new value:

```quill
hall = record venue = "Town Hall", guests = 120, paid = false
done = hall with paid = true
bigger = hall with guests = hall.guests + 30, paid = true

say done.paid
say bigger.guests
say hall.paid
```

```output
true
150
false
```

- The record you started from stays as it was, so `hall` doesn't need to be a `var`.
- Each change names a field the record already has, with a value of the same kind. `with` changes fields; to add a new one, write a new record.
- It works on records of a [type](types.md) too. The copy is checked against the type's rules again when it reaches a function that takes that type.

A field the record doesn't have is a mistake:

```quill,error
hall = record venue = "Town Hall", guests = 120
moved = hall with venu = "Garden"
```

```output
Problem on line 2 of example.quill:

    moved = hall with venu = "Garden"
                      ^^^^
hall has no field called venu.
Its fields are venue, guests. with changes fields a record already has.

Did you mean:  venue
```

## Asking for one field

When the list holds records, `sum` and `get` read one field from all of them. One record gives that one amount: `sum fees of school`. `get name, fee of roster` keeps several fields together. A dot reaches a field further in: `get place of desk.bookings`, or `get gpa of school.acceptances`. `count of roster` says how many records the list has, `average fee of roster` gives the typical fee, and `roster sorted by fee` puts them in order. [Asking for data](asking.md) shows each form. `for` stays when each record needs its own step.

```quill
sisters = record name = "Nchang Sisters", fee = 80000 USD
brass = record name = "Bamenda Brass", fee = 150000 USD
roster = list sisters, brass
say sum fee of roster
say get fee of roster
```

```output
230000 USD
80000 USD, 150000 USD
```

## Try it

1. Make a list of three prices and say the second one.
2. Walk that list with `for` and add the prices into a `var total`.
3. Make a record for a person, with a name and an age, and say the name.
4. `split "red,green,blue" by ","`, then `join` the pieces back `with " / "`.
5. Make a record for an order with `paid = false`, then a copy of it `with paid = true`. Say both.
6. Start with `var evens = list of number`, walk `1..10`, and `add` each number where `n % 2 == 0`. Say the list, then join it with `list 100` using `+`.
