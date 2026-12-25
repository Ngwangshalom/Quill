# What's Coming Next

Everything in the other chapters works today. This page is about what doesn't yet: three things Quill is meant to have, what you can do until then, and how to have a say. None of them has a date.

## Contracts proven for every value

A [contract](contracts.md) says what a function needs, like `require amount <= balance`. Today Quill checks it in two ways:

- **Before the program runs**, for calls whose values are written in the code. Quill tries those calls first.
- **While the program runs**, for every other call.

So a mistake can still wait until the program is running. Here `balance` changes along the way, and Quill can't try the last call beforehand:

```quill,error
fn withdraw(balance: USD, amount: USD) -> USD
  require amount <= balance
  return balance - amount

var balance = 100 USD
set balance = withdraw(balance, 60 USD)
say balance
set balance = withdraw(balance, 60 USD)
```

```output
40 USD
Problem on line 2 of example.quill:

      require amount <= balance
      ^^^^^^^^^^^^^^^^^^^^^^^^^
withdraw requires amount <= balance, but amount is 60 USD and balance is 40 USD.
The call on line 8 gave withdraw a value it doesn't accept. Check the value before calling withdraw.
```

The first withdrawal worked, and the second one stopped the program. The plan is for Quill to work out, before anything runs, whether a contract holds for every value that could arrive, and to point at the call where it might not.

**Until then:** compare the values yourself before the call, or give the function a [failure](failures.md) that the caller has to handle.

## Packages

A package is code someone else wrote that you can add to your program. Quill has no tool to find, download and update packages yet.

**Until then:** Quill's own modules, such as `web`, `db` and `math`, come with it, so there is nothing to install. To share your own functions and types between programs, put them in a file and [bring it in](bring.md). To use a file from someone else, copy it into your project, and read it first.

## Doing several things at once

A Quill program does one thing at a time, from top to bottom. If it asks two websites for something, the second request waits until the first has its answer. The plan is a safe way to do both at the same time, where two parts of a program can't spoil each other's values.

**Until then:** a [web service](web.md) already answers many requests at once, without you doing anything for it.

## Have a say

A plan can still change, and ideas from people who use Quill help to choose what comes first.

- To say what you miss, open an [issue on GitHub](https://github.com/Ngwangshalom/Quill/issues).
- To help build something, read the [contributor guide](https://github.com/Ngwangshalom/Quill/blob/main/CONTRIBUTING.md).
- To see what was finished lately, read the [version history](appendix-version-history.md).

## Try it

Change the program at the top of this page so that it says `Not enough money` instead of stopping. Use a `when` that compares `balance` with `60 USD` before the second withdrawal.
