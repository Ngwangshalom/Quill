# Repeating with for

Some work has to happen more than once: say every number from 1 through 10, add up a list of prices, print a row for each guest. A `for` loop repeats the lines under it, once for each number in a range. When those things are already gathered together, [Lists and records](groups.md) shows how `for` walks a list. When you want one field, a total, how many there are, an average, the records in order, or the records inside other records, [Asking for data](asking.md) does that in one line. `for` stays for the step each record needs on its own.

## Counting from one number to another

```quill
for i in 1..3
  say i
```

```output
1
2
3
```

Read it as: "for each number `i` in 1 through 3, say `i`."

- `i` is the number for this pass. The first pass it is `1`, then `2`, then `3`.
- `1..3` includes both ends. The loop runs for 1, 2, and 3, and then stops.
- The lines to repeat go **below** `for`, indented by **exactly 2 spaces**.
- Each pass, `i` moves to the next number by itself. You don't write `set` for it.

A range that starts after it ends does nothing. The lines under it are skipped, and the program continues:

```quill
for i in 3..1
  say i
say "done"
```

```output
done
```

`for i in 5..5` runs once, with `i` as `5`.

## Keeping a total

A total has to outlive each pass, so create a `var` before the loop, then change it inside with `set`:

```quill
var total = 0
for n in 1..4
  set total = total + n
say total
```

```output
10
```

That adds 1, then 2, then 3, then 4. `10` is their sum.

The end of the range is decided once, before the first pass. Changing a value inside the loop doesn't move the finish line. The loop's own name, `n`, can't be changed with `set`.

## Naming a step

A line inside the loop can give a name to something it works out, so the next lines are easier to read:

```quill
var total = 0
for table in 1..3
  seats = table * 4
  say "Table {table} has {seats} seats"
  set total = total + seats
say total
```

```output
Table 1 has 4 seats
Table 2 has 8 seats
Table 3 has 12 seats
24
```

`seats` is created again on every pass, with the value for that pass. It can be a `var` too, when the pass has to change it: `var left = seats`, then `set left = left - 1`. It starts over on the next pass.

## Names live inside the loop

`i` exists on the lines under the `for`, and nowhere else. So does every name the loop creates:

```quill,error
for i in 1..3
  say i
say i
```

If a value with that name already exists, the loop borrows the name while it runs. Afterwards the earlier value is still there:

```quill
i = 10
for i in 1..2
  say i
say i
```

```output
1
2
10
```

The range itself sees the earlier value. `for i in i..12`, when `i` is `10`, counts from 10 through 12.

## Common mistakes

The repeated lines have to be indented by exactly 2 spaces. On the same line as `for`, or back at the left edge, they aren't part of the loop.

A range is two dots. Three dots is a mistake:

```quill,error
for i in 1...3
  say i
```

Both ends of the range have to be numbers:

```quill,error
for i in 1.."3"
  say i
```

A name created inside the loop is gone when the loop ends:

```quill,error
for n in 1..4
  square = n * n
say square
```

```output
Problem on line 3 of example.quill:

    say square
        ^^^^^^
square was created on line 2 inside a for loop, so it only exists there.
It is created again on every pass. To use it after the for, create it before the for with var square = ..., then change it inside with set.
```

If the value has to be there after the loop, create it before the loop with `var`, then use `set` inside.

And a total created *inside* the loop starts over on every pass, so it never adds up. This one says `1`, `2`, `3`, not `1`, `3`, `6`:

```quill
for n in 1..3
  var total = 0
  set total = total + n
  say total
```

```output
1
2
3
```

Move `var total = 0` above the `for`.

## Try it

1. Say the numbers from 1 through 5.
2. Add those numbers into a `var total`, and say the total when the loop is finished. It should be 15.
3. Try `for i in 5..5`. How many lines does it print?
4. For each `n` from 1 through 5, name `n * n` as `square`, and say `"{n} times {n} is {square}"`.
