# Maybe

Some questions have no answer. A price list might not contain the name you asked for. `maybe` says the answer might be missing, and Quill will not run until you handle both cases.

```quill
fn find_price(name: text) -> maybe number
  when
    name == "bread" -> return found 2.50
    else -> return missing

when find_price("bread")
  found price -> say price
  missing -> say "none"
```

```output
2.50
```

`-> maybe number` means the function gives back a number, or it gives back nothing. `found 2.50` is the number. `missing` is the gap. `return missing` is allowed only inside a function that gives a maybe back.

`when` followed by the call opens that maybe. `found price` holds the number inside that case. `missing` is the other case. Both cases are required:

```quill,error
fn find_price(name: text) -> maybe number
  when
    name == "bread" -> return found 2.50
    else -> return missing

when find_price("bread")
  found price -> say price
```

```output
Problem on line 6 of example.quill:

    when find_price("bread")
    ^^^^
This when doesn't handle missing.
A maybe can be missing, and that case has to be handled too.

Did you mean:  missing -> say "none"
```

`say find_price("bread")` is a mistake too. `say` would hide the gap. Open the maybe with `when` first.

When a case needs more than one step, end its line at `->` and indent the steps below it, as with any `when` (see [Making Decisions with when](decisions.md)). `price` exists in the whole `found` block:

```quill
fn find_price(name: text) -> maybe number
  when
    name == "bread" -> return found 2.50
    else -> return missing

when find_price("bread")
  found price ->
    two = price * 2
    say "One costs {price}, two cost {two}"
  missing ->
    say "We don't sell that."
    say "Try bread."
```

```output
One costs 2.50, two cost 5.00
```

The kind after `maybe` can be `text`, `number`, `true/false`, a currency such as `USD`, or a list of one of those.

## A maybe that gives a value

When you only need a value either way, put the `when` where the value goes. Each case gives a value after `->`, and `found` names the value inside:

```quill
fn find_price(name: text) -> maybe number
  when
    name == "bread" -> return found 2.50
    else -> return missing

bread = when find_price("bread")
  found price -> price * 2
  missing -> 0
cake = when find_price("cake")
  found price -> price * 2
  missing -> 0

say "Two breads: {bread}. Two cakes: {cake}."
```

```output
Two breads: 5.00. Two cakes: 0.
```

## Is it there? `== missing`

Sometimes you only want to know whether there is a value, not what it is. `== missing` asks that, and `!= missing` asks the opposite. Both give `true` or `false`, so they work in a `when` or after `where`:

```quill
fn city_for(id: number) -> maybe text
  when
    id == 1 -> return missing
    else -> return found "Oslo"

a = record id = 1, city = city_for(1)
b = record id = 2, city = city_for(2)
orders = list a, b

say count of orders where city != missing
say get id of orders where city == missing
```

```output
1
1
```

Use `when` with `found` and `missing` when you need the value itself. Use `== missing` when the answer is yes or no.

Only a maybe can be missing. A plain value is always there, so asking is a mistake:

```quill,error
price = 2.50
say price == missing
```

```output
Problem on line 2 of example.quill:

    say price == missing
        ^^^^^
price is a Number, so it is always there and never missing.
Only a maybe can be missing, like a field written maybe text.
```

## Try it

1. Call `find_price("cake")` and handle both cases. The cake is missing.
2. Change the function so `"cake"` is found at `4`.
3. Remove the `missing` case and read what Quill says.
4. Turn the `missing` case into a block that says two lines: what was asked for, and that it isn't sold.
5. `say find_price("cake") == missing`, then try it with `"bread"`.
