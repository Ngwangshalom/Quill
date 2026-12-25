# Reading Quill's Errors

Everyone makes mistakes when programming, beginners and experts alike. What matters is how quickly you can understand and fix them. Quill's errors are designed to teach. In this chapter you'll learn how to read them and which tools help.

## The shape of an error

Every Quill error has the same parts:

```quill,error,file=shop.quill
greeting = "Hello"
say greting
```

```output
Problem on line 2 of shop.quill:

    say greting
        ^^^^^^^
There's no value called greting.
Values must be created with greting = ... before they can be used.

Did you mean:  say greeting
```

1. **Where:** the file and line, with `^^^` under the exact spot.
2. **What went wrong**, in the first sentence.
3. **Why** it's a problem, in the next sentence.
4. **Did you mean:** what Quill thinks you meant, when it can tell. Often you can copy it straight into your program.

In a terminal, **Problem** and the `^^^` under the spot are red, and **Did you mean:** is green, so the parts stand out at a glance. The words are the same without color, which is what you get when the output goes to a file or another program, or when the setting `NO_COLOR` is set.

## Quill checks before it runs

Before running anything, Quill reads your whole program and checks it. If it finds mistakes, it shows **all** of them and runs **nothing**, so a program never stops halfway through because of a typo on line 50:

```quill,error
say total
name = "Amina"
name = "Omar"
```

```output
Problem on line 1 of example.quill:

    say total
        ^^^^^
There's no value called total.
Values must be created with total = ... before they can be used.

Problem on line 3 of example.quill:

    name = "Omar"
    ^^^^
name already exists. It was created on line 2.
Values in Quill can't change once they're created, so give this one a different name.

Quill found 2 problems.
```

A few mistakes can only be found while running, like dividing by a value that turns out to be zero, or a failing `check`. Then the program stops at that line, with the same kind of explanation.

## quill check

`quill check` looks for mistakes without running anything. It's useful when a program does something you don't want to happen yet, like sending emails:

```text
$ quill check shop.quill
No problems found in shop.quill.
```

## quill explain

When you're not sure how Quill understood a line, ask it. `quill explain` takes the file and a line number:

```text
$ quill explain shop.quill:3

Line 3:  total = price * qty

  total         a new value (can't change)
  =             store the value on the right in total
  price * qty   a calculation, Number
  price         Number, created on line 1
  qty           Number, created on line 2
```

If the line has a problem, `quill explain` shows it too. A broken [contract](contracts.md) that Quill finds before running shows on the `require` or `ensure` line, and on the line of the call that breaks it.

## Common mistakes

| Mistake | What Quill says | Fix |
|---|---|---|
| `say "Hello` | This text starts with a quote but never ends. | add the closing `"` |
| `say greting` | There's no value called greting. | fix the spelling |
| `total = price + "5"` | You're adding Number (price) to Text ("5"). | remove the quotes: `5` |
| `set name = "Omar"` | name can't change, because it isn't marked var. | create it with `var` |
| `sya "hi"` | Quill doesn't know what to do with sya here. | `say "hi"` |
| `x = 1 < y < 10` | Quill compares two values at a time. | `1 < y and y < 10` |

## Coming from another language

If you know Python, JavaScript or another language, your fingers will type its words. Quill recognizes the common ones and shows its own way:

```quill,error
age = 20
if age >= 18
  say "Welcome"
```

```output
Problem on line 2 of example.quill:

    if age >= 18
    ^^
Quill has no if. It makes every decision with when.
Each case goes on its own line below when: the condition, ->, then what to do. The last case can be else.

Did you mean:  when
  age >= 18 -> say "yes"
```

| You write | Quill writes |
|---|---|
| `if x > 3` | `when`, then `x > 3 -> say "big"` on the next line |
| `while` | `for i in 1..10`, or a function that calls itself |
| `let x = 5` | `x = 5`, or `var x = 5` when it changes later |
| `x += 1` | `set x = x + 1` |
| `print("hi")` | `say "hi"` |
| `def`, `function` | `fn double(n: number) -> number` |
| `import math` | `bring math` |
| `class`, `struct` | `type Booking` |
| `null`, `None` | `missing`, for a [maybe](maybe.md) |
| `# note`, `// note` | `-- note` |
| `{` or `:` at the end of a line | nothing: indent the lines below by 2 spaces |

These words aren't reserved, so `use = 3` still creates a value called `use`.

A **Did you mean** shows the shape of the fix. For `if`, Quill can't know what you want to do, so it writes `say "yes"` where your own line goes. When Quill can't tell what you meant at all, it explains and leaves the suggestion out.

## Programs that are too deep

A program can also be too deep or too long for Quill to read: more than 64 brackets or blocks inside each other, or more than 500 steps in one value, like `1 + 1 + 1 + ...`. Programs people write don't come near that, but a program written by another program might. Quill says where it stopped reading. Give a part of the value its own name, and go on from there.

## If Quill ever crashes

Quill should never crash, whatever you type. If it does, that's a bug in Quill, not in your program. Please [report it](https://github.com/Ngwangshalom/Quill/issues) with the program that caused it.

## Try it

1. Make three different mistakes in one program and run `quill check`. Does Quill find all three?
2. Run `quill explain` on a line with a calculation.
3. Find an error message you think could be clearer, and suggest a better one on GitHub.
