# Keeping Passwords Safe

When people sign up to your service, they choose a password. Your service has to remember something, so it can check the password when they sign in again. But it must **never store the password itself**. Databases get copied, backups get lost, and people use the same password on many sites. If your database leaks, the passwords must not leak with it.

Quill's `passwords` module gives you two functions:

- `hash_password(password)` gives back text to store **in place of** the password.
- `check_password(password, stored)` says whether a password is the one that text was made from: `true` or `false`.

```quill
bring passwords

stored = hash_password("correct horse")
say check_password("correct horse", stored)
say check_password("Correct horse", stored)
```

```output
true
false
```

`bring passwords` goes at the top, like `bring web`, so a reader sees that the program handles passwords.

## What gets stored

The stored text looks like this (yours will be different):

```text
$argon2id$v=19$m=19456,t=2,p=1$7OmfGgVgiQ...$Wq3n...
```

It doesn't hold the password, and there's no way to turn it back into the password. Three things make it safe:

- **It's slow on purpose.** Making one takes about 20 milliseconds and 19 MB of memory. That's nothing for one person signing in, but someone who steals your database and tries to guess passwords can only try a few per second, instead of billions.
- **It's salted.** Each call mixes in new random letters (the salt), so the same password gives different text every time. Two people with the same password don't get the same stored text, and an attacker can't use a ready-made list of common passwords and their hashes.
- **It carries its own settings.** The text says how it was made (`argon2id`, `m=19456,t=2,p=1`), so `check_password` can always check it, even after Quill moves to stronger settings in a later version.

```quill
bring passwords

first = hash_password("secret")
second = hash_password("secret")
say first == second
say check_password("secret", first) and check_password("secret", second)
```

```output
false
true
```

This method is called **Argon2id**. It's the one security experts recommend for passwords today.

## Signing up and signing in

Here is a small service that keeps accounts in a [database](database.md). It needs a table first:

```quill,ignore
bring db
permit write "data"

made = change("data/shop.db", "create table accounts (email text primary key, password text)")
  on DatabaseFailed -> say "The database can't be opened."
```

Signing up stores the hash. Signing in reads it back and checks the password against it:

```quill,ignore
bring web
bring db
bring passwords
permit read "data"
permit write "data"

type Signup
  email: text
  password: text

type Account
  email: text
  password: text

route POST "/signup"
  form = request.body as Signup
    on Invalid -> respond 400, "Send an email and a password."
  when
    length of form.password < 12 -> respond 400, "Use a password of at least 12 letters."
  account = record email = form.email, password = hash_password(form.password)
  added = change("data/shop.db", "insert into accounts (email, password) values (:email, :password)", account)
    on DatabaseFailed -> respond 409, "That email already has an account."
  respond 201, "Welcome."

route POST "/login"
  form = request.body as Signup
    on Invalid -> respond 400, "Send an email and a password."
  matches = query("data/shop.db", "select email, password from accounts where email = :email", form) as list of Account
    on DatabaseFailed -> respond 503, "Try again in a moment."
    on Invalid -> respond 500, "The accounts table isn't what this route expects."
  when
    count of matches == 0 -> respond 401, "That email and password don't match."
  account = matches at 1
  when
    check_password(form.password, account.password) -> respond 200, "Signed in."
    else -> respond 401, "That email and password don't match."
```

Two things to notice:

- The column is called `password`, but what goes in it is always `hash_password(...)`, never the password.
- A wrong email and a wrong password get **the same answer**. If the service said "no account with that email", anyone could find out who has an account.

## Common mistakes

**Comparing stored text with `==`.** Each hash has a new salt, so hashing the password again never gives the stored text. This is always `false`, even for the right password:

```quill
bring passwords

stored = hash_password("correct horse")
say stored == hash_password("correct horse")
```

```output
false
```

Use `check_password("correct horse", stored)`.

**Using `hash` for passwords.** [`hash`](chance.md#a-fingerprint-hash) is SHA-256: the same text always gives the same letters, and computers make billions of them a second. That's right for a fingerprint of a code or a token, and wrong for a password.

**Forgetting `bring passwords`:**

```quill,error
stored = hash_password("correct horse")
```

```output
Problem on line 1 of example.quill:

    stored = hash_password("correct horse")
             ^^^^^^^^^^^^^
hash_password is part of Quill's passwords module, which this program doesn't bring.
Add bring passwords at the top, so a reader sees what the program uses.

Did you mean:  bring passwords
```

**Checking against text `hash_password` didn't make**, like a password stored by an older system, or the wrong column. Quill stops instead of answering `false`, so the mix-up is found at once instead of turning every sign-in away. It doesn't repeat the text, because it belongs to a user:

```quill,error
bring passwords

say check_password("correct horse", "5e884898da28047151d0e56f8dc62927")
```

```output
Problem on line 3 of example.quill:

    say check_password("correct horse", "5e884898da28047151d0e56f8dc62927")
        ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
check_password's second value isn't a stored password.
Give it the text hash_password made, like check_password(typed, user.password).
```

**Saying the password.** `say form.password` in a route writes it into the server's log, where anyone who reads the log can see it. Never `say` a password, and never send one back in a `respond`.

After a good sign-in, give the client a token with [Staying Signed In](sessions.md) so later requests do not send the password again.

## Try it

1. Hash your own made-up password twice, and `say` both. Check that they're different, and that `check_password` accepts both.
2. Change one letter of the password you check, and see `false`.
3. Build the signing-up service above. Sign up with `curl -X POST localhost:8080/signup -d '{"email": "amina@school.org", "password": "correct horse battery"}'`, then sign in with the right password and with a wrong one.
4. Sign up twice with the same email, and read the `409`.
