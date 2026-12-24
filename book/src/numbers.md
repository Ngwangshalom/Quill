# Numbers and Calculations

Quill's numbers are built for real-world work like prices, quantities and money. In this chapter you'll learn how to calculate, and why Quill's answers are always exact.

## Calculating

Quill uses the symbols you know from maths:

| Symbol | Meaning | Example | Result |
|---|---|---|---|
| `+` | add | `7 + 2` | `9` |
| `-` | subtract | `7 - 2` | `5` |
| `*` | multiply | `7 * 2` | `14` |
| `/` | divide | `7 / 2` | `3.5` |
| `%` | remainder after dividing | `7 % 2` | `1` |

```quill
price = 12.50
qty = 3
total = price * qty

say total
say total - 5
```

```output
37.50
32.50
```

## Order of operations

As in maths, `*`, `/` and `%` happen before `+` and `-`. Use brackets to change the order:

```quill
say 1 + 2 * 3
say (1 + 2) * 3
```

```output
7
9
```

A `-` in front of a value makes it negative:

```quill
balance = 20
say -balance
say 5 - 8
```

```output
-20
-3
```

## Numbers are exact

Many programming languages store numbers in a way that can't represent most decimals exactly, so `0.1 + 0.2` comes out as `0.30000000000000004`. That's a real problem when the numbers are money.

Quill's numbers are exact decimals:

```quill
say 0.1 + 0.2
say 100 * 1.05
```

```output
0.3
105.00
```

### Digits after the point

A number keeps the digits after the point that it was written with, so prices keep looking like prices:

```quill
say 0.10
say 0.10 + 0.2
say 1.50 * 2
```

```output
0.10
0.30
3.00
```

The rule is simple: the answer keeps as many digits after the point as the number that had the most.

Comparing ignores those extra zeros, so `0.10` and `0.1` are equal.

### Dividing

Some divisions never end, like 1 ÷ 3 = 0.3333... Quill keeps up to 20 digits after the point:

```quill
say 10 / 4
say 1 / 3
```

```output
2.5
0.33333333333333333333
```

It keeps fewer only when the whole answer would otherwise need more than 38 digits, the most a number can hold.

### How big?

A Quill number can hold up to 38 digits in total, before and after the point. That's more than enough for any amount of money. If a calculation grows bigger than that, Quill stops and tells you, rather than quietly giving a wrong answer.

Multiplying long decimals by each other adds up their digits: two numbers with 15 digits after the point make one with 30. When an exact answer would need more than 38 digits, Quill keeps 20 digits after the point and rounds the last one half to even, as dividing does. Only the digits far past the point are rounded, and a calculation that fitted before gives exactly the same answer.

## Dividing by zero

Dividing by zero has no answer. If you write it directly, Quill catches it before running:

```quill,error
say 10 / 0
```

```output
Problem on line 1 of example.quill:

    say 10 / 0
             ^
This divides by zero, which has no answer.
Dividing by zero isn't allowed, so use a number other than 0.
```

If a value only turns out to be zero while the program runs, Quill stops at that line and explains:

```quill,error
var count = 0
say "Starting"
say 100 / count
```

```output
Starting
Problem on line 3 of example.quill:

    say 100 / count
        ^^^^^^^^^^^
This divides by zero, which has no answer.
The number on the right was 0 when this line ran. Use when to handle zero before dividing.
```

You'll learn how to handle this with `when` in [Making Decisions](decisions.md).

## Numbers and text don't mix

Calculations only work on numbers. Adding text to a number is a mistake, and Quill finds it before running anything:

```quill,error,file=shop.quill
price = 100
total = price + "5"
```

```output
Problem on line 2 of shop.quill:

    total = price + "5"
                    ^^^
You're adding Number (price) to Text ("5").
Quill won't guess which one you meant.

Did you mean:  total = price + 5
```

`"5"` in quotes is text, not a number. Quill won't guess whether you wanted to add numbers (105) or join text ("1005"), so it asks you to say which.

## Square roots and angles: bring math

Some calculations need more than `+ - * /`: the length of a diagonal, or the distance between two pins on a map. Bring Quill's `math` module for them:

```quill
bring math

say sqrt(16)
say sqrt(2)
say sqrt(3 * 3 + 4 * 4)
say radians(180)
say sin(radians(30))
say cos(radians(90))
```

```output
4
1.414213562373095
5
3.141592653589793
0.5
0
```

| Function | Gives |
|---|---|
| `sqrt(n)` | the square root of `n`, which is 0 or more |
| `sin(angle)`, `cos(angle)`, `tan(angle)` | the sine, cosine and tangent of an angle in radians |
| `asin(n)`, `acos(n)` | the angle whose sine or cosine is `n`, from -1 through 1 |
| `atan2(y, x)` | the angle from the x axis to the point `x`, `y` |
| `radians(degrees)` | an angle in degrees, in radians |

Angles are in **radians**, as in most languages. `radians(30)` turns 30 degrees into radians, and `radians(180)` is π.

A square root or a sine usually has no end to its digits, so these answers aren't exact the way `0.1 + 0.2` is. Quill keeps 15 digits after the point and rounds the last one. That's why `cos(radians(90))` is exactly `0`, not a tiny number like `0.0000000000000000612`. Round the answer you show: `round km to 1 places`.

`bring math` goes at the top, like `bring web`, so a reader sees that the program does geometry. Without it, `sqrt` is an ordinary name you can use for something else. The [places example](https://github.com/Ngwangshalom/Quill/tree/main/examples/places) works out the distance between two map pins.

Common mistakes:

- **Forgetting `bring math`.** Quill says `sqrt is part of Quill's math module` and suggests the line.
- **Degrees instead of radians.** `sin(30)` is the sine of 30 radians. Write `sin(radians(30))`.
- **The square root of a negative number.** `sqrt(0 - 4)` stops the program: no ordinary number squares to -4.

## Try it

1. A café sells coffee for 3.50 and cake for 4.25. Calculate the cost of 2 coffees and 1 cake.
2. Add 5% tax to your answer by multiplying by 1.05. How many digits does the answer have after the point? Why?
3. Use `%` to find the remainder when 17 is divided by 5.
4. Write `say 2 * "3"` and read the error.
5. With `bring math`, work out the diagonal of a 3 by 4 rectangle with `sqrt`. Then the diagonal of a 1 by 1 square.
