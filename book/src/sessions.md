# Staying Signed In

After someone signs in with a [password](passwords.md), your service needs a way to know it is still them on later requests. Quill's `sessions` module gives two tools for that:

- `issue_token()` makes a long random text to send once.
- `bearer of request` reads `Authorization: Bearer …` as a [maybe](maybe.md): `found` with the token, or `missing` when the header is absent or not Bearer.

Store `hash token` in your database, never the token itself. The next request sends the raw token; you hash it again and look for that fingerprint.

```quill
bring sessions

token = issue_token()
say length of token
say token == issue_token()
```

```output
64
false
```

`bring sessions` goes at the top, like `bring passwords`, so a reader sees that the program keeps people signed in.

## Issuing a token

`issue_token()` is 64 hex letters from the computer's random source. Each call is different. Give the token to the client once, in the answer body (or a header), and keep only `hash token` on the server.

```quill,ignore
bring web
bring db
bring passwords
bring sessions
permit read "data"
permit write "data"

type Login
  email: text
  password: text

type Account
  email: text
  password: text

type Session
  token: text
  email: text

route POST "/login"
  form = request.body as Login
    on Invalid -> respond 400, "Send an email and a password."
  matches = query("data/shop.db", "select email, password from accounts where email = :email", form) as list of Account
    on DatabaseFailed -> respond 503, "Try again in a moment."
    on Invalid -> respond 500, "The accounts table isn't what this route expects."
  when
    count of matches == 0 -> respond 401, "That email and password don't match."
  account = matches at 1
  when
    not check_password(form.password, account.password) -> respond 401, "That email and password don't match."
  token = issue_token()
  session = record token = hash token, email = account.email
  saved = change("data/shop.db", "insert into sessions (token, email) values (:token, :email)", session)
    on DatabaseFailed -> respond 503, "Try again in a moment."
  respond 200, record token = token
```

## Reading the Bearer header

Inside a route, `bearer of request` is `maybe text`. Open that maybe with `when`, then `found` / `missing`, so a missing header is not a crash:

```quill,ignore
bring web
bring db
bring sessions
permit read "data"

type Session
  token: text
  email: text

fn email_for(key: text) -> maybe text
  fails DatabaseFailed, Invalid
  lookup = record token = hash key
  matches = try query("data/shop.db", "select token, email from sessions where token = :token", lookup) as list of Session
  when
    count of matches == 0 -> return missing
  session = matches at 1
  return found session.email

route GET "/me"
  when bearer of request
    found key ->
      person = email_for(key)
        on DatabaseFailed -> respond 503, "Try again in a moment."
        on Invalid -> respond 500, "The sessions table isn't what this route expects."
      when person
        found email -> respond 200, record email = email
        missing -> respond 401, "That token isn't signed in."
    missing -> respond 401, "Send Authorization: Bearer …"
```

The `found key ->` case holds several lines, indented below it (see [More than one line in a case](decisions.md#more-than-one-line-in-a-case)). `key` and `person` exist only there.

A client then calls:

```bash
curl -H "Authorization: Bearer THE_TOKEN" localhost:8080/me
```

## Common mistakes

**Storing the raw token.** Anyone who copies the database could use every session. Store `hash token`, the same way [chance](chance.md#a-fingerprint-hash) fingerprints a code.

**Comparing tokens with `==` after hashing again.** `hash token` is stable for the same text, so looking up `hash key` in the database is the check. Do not use `hash_password` for tokens: it is slow on purpose and salted, so the same token never matches a stored line.

**Forgetting `bring sessions`:**

```quill,error
token = issue_token()
```

```output
Problem on line 1 of example.quill:

    token = issue_token()
            ^^^^^^^^^^^
issue_token is part of Quill's sessions module, which this program doesn't bring.
Add bring sessions at the top, so a reader sees what the program uses.

Did you mean:  bring sessions
```

**Writing `bearer of` outside a route**, or on something that isn't the request:

```quill,error
bring sessions

key = bearer of "no"
```

```output
Problem on line 3 of example.quill:

    key = bearer of "no"
                    ^^^^
bearer of needs the request a route gets, but "no" is Text.
Write bearer of request inside a route.
```

## Try it

1. Call `issue_token()` twice and `say` that they differ, and that each is 64 letters long.
2. Extend the [password](passwords.md) sign-in example: after a good password, issue a token, store `hash token`, and answer with the raw token.
3. Add `GET /me` that reads `bearer of request`, looks up the hash, and answers the email.
4. Call `/me` with a good Bearer token and with none, and read `200` then `401`.
