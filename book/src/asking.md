# Asking for data

A large program, such as a bank, often wants one field from many records, the total of those amounts, how many records there are, their average, the total for each group, or the records in order. `get`, `sum`, `count`, `average`, `by`, and `sorted by` ask for that data in one line. `for` is still there when each record needs its own step. One record stays a record. A list wraps several records, and a record wraps a list when one thing owns many items. [When a value wraps another](groups.md#when-a-value-wraps-another) shows each case.

`get` and `sum` are the usual choice for reading and totaling. You name the field. Quill walks the list. A missing amount is left out. `for` is the choice when this row is confirmed and the next row is declined, because each row does different work.

## The total

`sum` adds one field of every record in a list:

```quill
sisters = record name = "Nchang Sisters", fee = 80000 USD
brass = record name = "Bamenda Brass", fee = 150000 USD
roster = list sisters, brass

say sum fee of roster
```

```output
230000 USD
```

Read it as: "sum the fee of the roster." Each record has `fee`. Quill adds the amounts. You do not write the adding.

The same line reads one record. The sum is that one amount:

```quill
school = record name = "Harvard", fees = 10000

say sum fees of school
```

```output
10000
```

When an amount might be missing, `sum` adds the ones that are there:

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

Quiet Hour has no fee, so it is left out. The till is the money that exists. If every amount is missing, the sum is `0` in that currency.

`sum` only adds a number or an amount of money:

```quill,error
sisters = record name = "Nchang Sisters", fee = 80000 USD
roster = list sisters
say sum name of roster
```

```output
Problem on line 3 of example.quill:

    say sum name of roster
            ^^^^
sum adds amounts, but name is Text.
Name a number or an amount of money: sum fee of roster.
```

### The total of a plain list

A list can hold the amounts themselves, with no records around them. Then there is no field to name, so leave it out:

```quill
prices = list 3.50, 4.25, 2
fees = list 80000 USD, 150000 USD

say sum of prices
say sum of fees
```

```output
9.75
230000 USD
```

Read it as: "the sum of the prices." For the typical price, write [`average of prices`](#the-average). An empty list adds up to `0`, or to `0` in its currency for a list of money.

With a list of records, Quill needs to know which field to add:

```quill,error
sisters = record name = "Nchang Sisters", fee = 80000 USD
roster = list sisters
say sum of roster
```

```output
Problem on line 3 of example.quill:

    say sum of roster
               ^^^^^^
roster holds records, so sum needs a field before of.
sum fee of roster reads the fee of each record.

Did you mean:  sum fee of roster
```

## One field from every record

`get` takes one field and gives you a list:

```quill
sisters = record name = "Nchang Sisters", fee = 80000 USD
brass = record name = "Bamenda Brass", fee = 150000 USD
roster = list sisters, brass

say get fee of roster
```

```output
80000 USD, 150000 USD
```

A missing amount is left out, the same way `sum` leaves it out. The list holds the fees that exist.

## Several fields

Name every field you need, separated by commas. `get` gives a list of records that keep only those fields, in the order you wrote them:

```quill
sisters = record name = "Nchang Sisters", age = 24, fee = 80000 USD
brass = record name = "Bamenda Brass", age = 31, fee = 150000 USD
roster = list sisters, brass

people = get name, age, fee of roster
person = people at 1
say person.name
say person.age
say person.fee
```

```output
Nchang Sisters
24
80000 USD
```

`person` is the first record. `person.name` reads its name. `(people at 1).name` is the same value. The parentheses are there because a dot binds to the value just before it, and that value would be the number `1`.

The first record in `people` has `name`, `age`, and `fee`. It does not have any other field the original record had.

`say people` shows the whole list, one record on each line:

```quill
sisters = record name = "Nchang Sisters", age = 24, fee = 80000 USD
brass = record name = "Bamenda Brass", age = 31, fee = 150000 USD
roster = list sisters, brass

say get name, fee of roster
```

```output
name: Nchang Sisters, fee: 80000 USD
name: Bamenda Brass, fee: 150000 USD
```

The same line reads one record. The result is one record with only the fields you named:

```quill
school = record
  name = "Harvard"
  location = "United Kingdom"
  year = 2026
  fees = 10000

data = get name, location, year, fees of school
say data.name
say data.fees
```

```output
Harvard
10000
```

Name each field once:

```quill,error
sisters = record name = "Nchang Sisters", fee = 80000 USD
roster = list sisters
say get name, name of roster
```

```output
Problem on line 3 of example.quill:

    say get name, name of roster
                  ^^^^
name is already in this get.
Name each field once: get name, fee of roster.
```

## A field further in

The value after `of` can be a field of another record. Write the path.

```quill
school = record
  name = "Harvard"
  acceptances = record gpa = 4.0, sat = 1500

say get gpa of school.acceptances
```

```output
4.0
```

`school.acceptances` is one record, so this is that one number.

A list can sit on a record the same way. The place and the acts are already on each booking:

```quill
up = record place = "Up Station", acts = list "Bamenda Brass", "Hilltop Duo"
old = record place = "Old Town", acts = list "Market Drums"
desk = record bookings = list up, old

say get place of desk.bookings

first = desk.bookings at 1
say first.place
say first.acts
```

```output
Up Station, Old Town
Up Station
Bamenda Brass, Hilltop Duo
```

`desk.bookings` is the list. `get place of desk.bookings` is every place. `first` is the first booking, so `first.place` and `first.acts` need no parentheses.

## Records inside other records

`with` and `in` name the list and the field embedded in it, starting from the record that holds the list. The acts come back with the bookings:

```quill
up = record place = "Up Station", acts = list "Bamenda Brass", "Hilltop Duo"
old = record place = "Old Town", acts = list "Market Drums"
roster = record bookings = list up, old

tonight = get bookings with acts in roster
first = tonight at 1
say first.place
```

```output
Up Station
```

`bookings` is the list you want. `acts` is the data embedded in each booking. `in roster` is where those records live. `tonight` is the bookings, and each one still has its acts.

The same line works when the bookings are inside a list of records. Quill gathers them into one list:

```quill
up = record place = "Up Station", acts = list "Bamenda Brass"
old = record place = "Old Town", acts = list "Market Drums"
saturday = record day = "Saturday", bookings = list up
sunday = record day = "Sunday", bookings = list old
nights = list saturday, sunday

all = get bookings with acts in nights
second = all at 2
say second.place
```

```output
Old Town
```

The embedded field has to be there:

```quill,error
up = record place = "Up Station", acts = list "Bamenda Brass"
roster = record bookings = list up
say get bookings with guest in roster
```

```output
Problem on line 3 of example.quill:

    say get bookings with guest in roster
                          ^^^^^
This record has no field called guest.
Its fields are place, acts.
```

## Only some records: where

Often you want only some of the records: the students who passed, the fees that are not paid yet. `where` keeps the records whose condition is true, in the same order:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

passed = students where score >= 50
say get name of passed
```

```output
Amina, Omar
```

Read it as: "the students where the score is 50 or more." Inside the condition, `score` is the field of each record. You don't write `student.score`, and you don't write the loop.

`where` works right inside `get` and `sum`, so one line can pick the records and ask for their data:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

say get name of students where score >= 50
say sum fee of students where paid == false
```

```output
Amina, Omar
500 USD
```

Join conditions with `and` and `or`, or write `where` again. Both lines below keep only Omar:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

say get name of students where score >= 50 and paid == false
say get name of students where score >= 50 where paid == false
```

```output
Omar
Omar
```

The text tools work in a condition too, so `where` can look inside text:

```quill
amina = record name = "Amina Okafor", email = "amina@school.org"
omar = record name = "Omar Diallo", email = "omar@mail.com"
students = list amina, omar

say get name of students where email ends with "school.org"
say get name of students where name contains "Omar"
```

```output
Amina Okafor
Omar Diallo
```

The condition can read values from outside, too. A field comes first: if the records have a `score`, then `score` in the condition is the record's score.

```quill
amina = record name = "Amina", score = 80
omar = record name = "Omar", score = 64
students = list amina, omar

pass_mark = 70
say get name of students where score >= pass_mark
```

```output
Amina
```

A list of numbers, money, text or dates has no fields to read. There, each item is called `it`:

```quill
prices = list 80, 250, 120, 40
names = list "Amina", "Omar", "Ama"

say prices where it > 100
say sum of prices where it > 50 and it < 200
say names where it starts with "Am"
```

```output
250, 120
200
Amina, Ama
```

Read the first one as: "the prices where it is more than 100." `it` is a word only inside `where`, and only for a list with no records, so you can still use `it` as a name elsewhere.

When no record matches, the answer is an empty list, not a problem:

```quill
amina = record name = "Amina", score = 80
students = list amina

say students where score > 100
```

```output
an empty list
```

`for` can walk the records that match: `for s in students where paid == false`.

## How many: count

`count of` says how many items a list has:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

say count of students
say count of students where score >= 50
say count of students where paid == false
```

```output
3
2
2
```

Read it as: "the count of the students where the score is 50 or more." With `where`, only the records that match are counted. You don't keep a counter and add 1 to it in a loop.

A count is a number, so it fits wherever a number does: inside text, in a `when`, or in a calculation:

```quill
amina = record name = "Amina", score = 80
omar = record name = "Omar", score = 64
students = list amina, omar

say "{count of students} students"
when
  count of students >= 30 -> say "The class is full."
  else -> say "There is room for {30 - count of students} more."
```

```output
2 students
There is room for 28 more.
```

`count` is a Quill word only right before `of`. A value of your own can still be called `count`:

```quill
var count = 0
set count = count + 1
say count
```

```output
1
```

## The average

`average` adds one field of every record and divides by how many there are:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

say average score of students
say average fee of students
say average score of students where score >= 50
```

```output
63
333.33 USD
72
```

The fees add up to 1000 USD, and a third of that is 333.333... USD. Money is rounded to whole cents, half to even, the way `round total to cents` rounds it. A number keeps every digit. To show fewer, round it: `round average score of students to 1 place`.

A missing amount is left out, the same way `sum` leaves it out. The average is of the amounts that are there.

A plain list of numbers or money has no field to name, so leave it out, as with `sum of`:

```quill
prices = list 3.50, 4.25, 2
say average of prices
say average of list 10 USD, 10 USD, 5 USD
```

```output
3.25
8.33 USD
```

An average of nothing has no answer, so Quill stops and says so:

```quill,error
amina = record name = "Amina", score = 80
students = list amina

say average score of students where score > 90
```

```output
Problem on line 4 of example.quill:

    say average score of students where score > 90
        ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
There is nothing to average: students where score > 90 has no score.
An average needs at least one. Check count of students where score > 90 first, in a when.
```

When the list might be empty, check its count first:

```quill
amina = record name = "Amina", score = 80
students = list amina

top = students where score > 90
when
  count of top > 0 -> say average score of top
  else -> say "No one scored above 90."
```

```output
No one scored above 90.
```

Like `count`, `average` is a Quill word only when `of`, or a field and `of`, come after it. `fn average(total: number, many: number)` is still a function you can write.

## For each group: by

Put `by` and a field after `sum`, `count` or `average`, and you get one answer for each value of that field: the total fee for each status, how many orders came from each city, or the typical fee in each city.

```quill
type Status is one of pending, paid

a = record id = 1, status = Status.paid, fee = 300 USD, city = "Oslo"
b = record id = 2, status = Status.pending, fee = 120 USD, city = "Lagos"
c = record id = 3, status = Status.paid, fee = 80 USD, city = "Lagos"
orders = list a, b, c

for row in sum fee of orders by status
  say "{row.status}: {row.fee}"

for row in count of orders by city
  say "{row.city}: {row.count}"
```

```output
paid: 380 USD
pending: 120 USD
Oslo: 1
Lagos: 2
```

Read it as: "the sum of the fee of the orders, by status." The answer is a list with one row for each status. Each row is a record with two fields: the status, and the total. The total keeps the name of the amount, so `sum fee` gives rows with `fee`. `count` gives rows with `count`, and `average fee` rows with `fee`, the average of that group. The rows come in the order their value first appears in the list. A record whose value is `missing` is left out, the way `sum` leaves out a missing amount.

You don't keep a running total for each group, and you don't need a record of totals to fill in by hand. `for` walks the rows, the same way it walks any list.

`where` and `sorted by` go right after the list, before `by`, so you can group only some records:

```quill
a = record city = "Oslo", fee = 300 USD
b = record city = "Lagos", fee = 120 USD
c = record city = "Lagos", fee = 80 USD
orders = list a, b, c

for row in sum fee of orders where fee > 100 USD by city
  say "{row.city}: {row.fee}"
```

```output
Oslo: 300 USD
Lagos: 120 USD
```

The rows are a list, so you can give them a name and ask them for more: `totals = sum fee of orders by city`, then `say get city of totals sorted by highest fee` lists the cities from the biggest total down.

`by` groups the records of a list. One record has nothing to group:

```quill,error
order = record city = "Oslo", fee = 300 USD
say count of order by city
```

```output
Problem on line 2 of example.quill:

    say count of order by city
                 ^^^^^
order is a record with city, fee, and by groups the records of a list by one of their fields.
count of orders by status gives one row for each status.
```

`by` is a Quill word only after `sum … of`, `count of`, `average … of` or `sorted`, so it stays free as a name. Inside `split`, `by` still names the shares: `split sum fee of orders by list 70, 30` shares out the total.

## In order: sorted by

`sorted by` puts the records of a list in order of one field. The lowest comes first:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

say get name of students sorted by score
say get name of students sorted by highest score
say get name of students sorted by name
```

```output
John, Omar, Amina
Amina, Omar, John
Amina, John, Omar
```

`sorted by highest score` puts the highest first. `sorted by lowest score` is the same as `sorted by score`, for when you want the line to say it. Numbers and money go from smallest to largest. Text goes in alphabetical order, with capital and small letters together. Two records with the same value keep the order they had.

`sorted by` goes after `where`, so one line can pick the records and put them in order:

```quill
amina = record name = "Amina", score = 80, fee = 500 USD, paid = true
omar = record name = "Omar", score = 64, fee = 300 USD, paid = false
john = record name = "John", score = 45, fee = 200 USD, paid = false
students = list amina, omar, john

for student in students where paid == false sorted by highest fee
  say "{student.name} owes {student.fee}"
```

```output
Omar owes 300 USD
John owes 200 USD
```

A list of numbers, money, text, dates or times has no field to name. `sorted` alone puts its lowest item first, and `sorted by highest` its highest:

```quill
scores = list 64, 80, 45
names = list "Omar", "Amina", "John"

say scores sorted
say scores sorted by highest
say join (names sorted) with " / "
```

```output
45, 64, 80
80, 64, 45
Amina / John / Omar
```

Inside a longer line, like the `join` here, put brackets around the sorted list. `sorted` gives back a new list. `scores` itself keeps the order it had; to change a `var` list, write `set scores = scores sorted`.

The first record of a sorted list is the top one. Name it, then read its fields:

```quill
amina = record name = "Amina", score = 80
omar = record name = "Omar", score = 64
students = list amina, omar

ranked = students sorted by highest score
top = ranked at 1
say "Top of the class: {top.name}"
```

```output
Top of the class: Amina
```

## Finding one: first of

`first of` takes the first item of a list. Put `where` after the list, and it finds the first record that matches:

```quill
amina = record id = 1, name = "Amina", paid = true
omar = record id = 7, name = "Omar", paid = false
students = list amina, omar

when first of students where id == 7
  found student -> say "Found {student.name}"
  missing -> say "No student 7"

when first of students where id == 9
  found student -> say "Found {student.name}"
  missing -> say "No student 9"
```

```output
Found Omar
No student 9
```

The list might have nothing that matches, so `first of` gives a [maybe](maybe.md): `when` opens it, with a case for `found` and one for `missing`. Quill won't let you forget the `missing` case, so a lookup that finds nothing can't surprise you later.

`first of` works with `sorted by` too: `first of students sorted by highest score` is the top student.

Using it without `when` is a mistake, because the answer might be missing:

```quill,error
students = list (record id = 1, name = "Amina")
say first of students where id == 1
```

```output
Problem on line 2 of example.quill:

    say first of students where id == 1
    ^^^
say would hide that this might be missing.
Open it with when, and handle found and missing. The value inside is a record with id, name.
```

## When each row needs its own step

`for` still walks every item. Use it when the work is different for each one: say the name, or decide that this booking is declined.

```quill
sisters = record name = "Nchang Sisters", fee = 80000 USD
brass = record name = "Bamenda Brass", fee = 150000 USD
roster = list sisters, brass

for act in roster
  say act.name
```

```output
Nchang Sisters
Bamenda Brass
```

Ask with `get`, `sum`, `count`, or `average` when you want the data, the total, how many, or the typical amount. Add `where` to keep only some records, and `sorted by` to put them in order. Repeat with `for` when each record needs a step of its own. A program can use both.

## Common mistakes

A dot binds to the value just before it. `people at 1.name` asks the number `1` for a field:

```quill,error
sisters = record name = "Nchang Sisters", age = 24, fee = 80000 USD
roster = list sisters
people = get name, age, fee of roster
say people at 1.name
```

```output
Problem on line 4 of example.quill:

    say people at 1.name
                    ^^^^
1 is Number, so it has no fields.
A dot reads a field of a record, like address.city.
```

Give the record a name first: `person = people at 1`, then `say person.name`.

A name in a `where` condition has to be a field of the records, or a value you made:

```quill,error
amina = record name = "Amina", score = 80
students = list amina

say students where scor >= 50
```

```output
Problem on line 4 of example.quill:

    say students where scor >= 50
                 ^^^^^
The records in students have no field called scor, and there's no value called scor.
Their fields are name, score.

Did you mean:  score
```

A `where` condition runs to the end of the line. In a `check`, name the answer first, so the comparison isn't read as part of the condition:

```quill
amina = record name = "Amina", score = 80
omar = record name = "Omar", score = 64
students = list amina, omar

pass_total = sum score of students where score >= 50
check pass_total == 144
```

Inside `where`, the list's own name is still the whole list. Each item is `it`:

```quill,error
scores = list 80, 64, 45

say scores where scores > 50
```

```output
Problem on line 3 of example.quill:

    say scores where scores > 50
               ^^^^^
scores is the whole list here, not one item of it.
Inside where, each item of the list is called it.

Did you mean:  scores where it > 50
```

`sorted` puts a plain list in order, but records need the field to go by:

```quill,error
amina = record name = "Amina", score = 80
students = list amina

say students sorted
```

```output
Problem on line 4 of example.quill:

    say students sorted
                 ^^^^^^
students holds records, so sorted needs by and the field to put in order.
roster sorted by fee puts the lowest fee first, and roster sorted by highest fee the highest.

Did you mean:  students sorted by name
```

`count of` counts a list. One record is not a list, so there is nothing to count:

```quill,error
amina = record name = "Amina", score = 80

say count of amina
```

```output
Problem on line 3 of example.quill:

    say count of amina
                 ^^^^^
amina is one record, and count of counts the items in a list.
count of roster is how many records roster has.
```

## Try it

1. Make two records with a `fee` in USD, put them in a list, and `say` the `sum`.
2. `get` the fees into their own list and `say` that list.
3. Add a record whose fee is `missing`, and check that the sum left it out.
4. Put two bookings on a desk and `say get place of desk.bookings`.
5. Give each record a `paid` field. `say sum fee of roster where paid == false` to see what is still owed.
6. `say count of roster where paid == false` to see how many still owe, and `say average fee of roster` for the typical fee.
7. `say get name of roster sorted by highest fee`. Then sort by `name` and read the order. Make a plain list of prices too, and `say prices sorted`, then `say prices where it > 100`.
8. Give each record an `id`, and find one with `when first of roster where id == 2`. Then look for an id that isn't there.
9. Give each record a `city`, and `say count of roster by city`. Then try `sum fee of roster by city` and `average fee of roster by city`.
