# Building a Web Service

A backend answers requests: a phone app asks for a booking, a website sends a new order, another service checks a price. Quill's `web` module turns a program into a web service with two words: `route` and `respond`.

```quill,ignore
bring web

route GET "/hello/{name}"
  respond 200, "Hello, {name}!"
```

Run it with `quill run hello.quill`, and Quill answers:

```text
Serving 1 route on http://localhost:8080 with 120 workers. Press Ctrl+C to stop.
```

Open `http://localhost:8080/hello/Amina` in a browser, and the page says `Hello, Amina!`.

- `bring web` brings Quill's `web` module.
- `route GET "/hello/{name}"` says what to do when a request asks for a page with `GET` at a path like `/hello/Amina`. `{name}` matches any part of the path, and inside the route it is a value: here, the text `"Amina"`.
- `respond 200, "Hello, {name}!"` answers. The number is the status: `200` means it worked. Text is sent as it is.

The examples in this chapter start a server that keeps running, so the book shows them without running them.

## Respond

Every route ends each path with `respond STATUS, VALUE`, the same way a function ends with `return`. The statuses you'll use most:

| Status | Means |
|---|---|
| `200` | It worked. |
| `201` | Something new was made. |
| `400` | The request was wrong, like a booking without a venue. |
| `404` | There's nothing there. |

Text is sent as plain text. Any other value, like a record or a list, is sent as [JSON](json.md):

```quill,ignore
bring web

type Act
  name: text
  fee: USD

route GET "/acts"
  brass = Act name = "Bamenda Brass", fee = 150000 USD
  sisters = Act name = "Nchang Sisters", fee = 80000 USD
  respond 200, list brass, sisters
```

`GET /acts` answers `[{"name":"Bamenda Brass","fee":150000},{"name":"Nchang Sisters","fee":80000}]`.

## The request

Inside a route, `request` holds what was asked: `request.method` (like `"POST"`), `request.path`, `request.query` (what comes after `?` in the address), `request.body`, the text that was sent, and `request.headers`, a record of the request's headers.

Header names are lowercase, with `-` written as `_`: `Authorization` is `request.headers.authorization`, and `Content-Type` is `request.headers.content_type`.

```quill,ignore
bring web

route GET "/me"
  respond 200, request.headers.authorization
```

To read one value from the query string (`?page=2&q=brass+band`) or from a `Cookie` header without crashing when it is absent, use `query_param(request, name)` and `cookie(request, name)`. Both give back a [maybe text](maybe.md):

```quill,ignore
bring web

route GET "/acts"
  when query_param(request, "page")
    found page -> respond 200, "Page {page}"
    missing -> respond 200, "Page 1"

route GET "/account"
  when cookie(request, "session")
    found key -> respond 200, "Signed in with {key}"
    missing -> respond 401, "Sign in first."
```

`query_param` decodes `+` and `%20` to spaces, and `cookie` trims whitespace and optional surrounding quotes. To set a cookie on an answer, pass a `Set-Cookie` header to `respond`:

```quill,ignore
bring web

route POST "/login"
  respond 200, "Signed in.", list "Set-Cookie: session=abc123; HttpOnly; SameSite=Lax; Path=/"
```

A body is usually JSON. Read it as a type with `as`, and every rule is checked before your code uses it:

```quill,ignore
bring web

type Booking
  venue: text
  guests: number where 1..500
  fee: USD

route POST "/bookings"
  booking = request.body as Booking
    on Invalid -> respond 400, "That isn't a booking."
  respond 201, booking
```

A request with 9000 guests gets `400 That isn't a booking.`, and the route never holds a `Booking` that breaks its rules. `on Invalid -> respond ...` answers and ends the route there, the same way `on` ends a function.

To tell the caller which field to fix, name the [reason](failures.md#why-it-failed-reasons): `on Invalid why -> respond 400, why` answers `400 guests is 9000, but it has to be from 1 through 500`.

## Headers on the answer

`respond` can send headers after the value, as a list of text. Each one looks like `"Name: value"`, the same way [`send`](http.md) writes them:

```quill,ignore
bring web

route GET "/secret"
  respond 200, "ok", list "X-Token: secret"
```

## Is it really from Stripe? `signed_by`

A payment service tells you that someone paid by sending a request to one of your routes. Anyone can send a request to that address, so check who it is from before you believe it.

Such a service signs each message with a secret that only it and you know. `signed_by(request, service, secret)` is `true` when the signature is right:

```quill,ignore
bring web
permit env "STRIPE_SECRET"

type Event
  id: text

route POST "/stripe"
  when env("STRIPE_SECRET")
    missing -> respond 500, "STRIPE_SECRET isn't set."
    found secret ->
      when
        not signed_by(request, "stripe", secret) -> respond 400, "This isn't from Stripe."
      event = request.body as Event
        on Invalid why -> respond 400, why
      say "Stripe sent {event.id}"
      respond 200, "Thank you."
```

Stripe shows the secret, which starts with `whsec_`, when you add your route's address as a webhook endpoint. It isn't your API key.

`signed_by` is `false` when the signature is missing, when the message was changed on the way, or when it was signed with another secret. For Stripe it is also `false` when the message was signed more than 5 minutes ago, so a copied message can't be used again later.

| Service | Reads the header | Time limit |
|---|---|---|
| `"stripe"` | `Stripe-Signature` | 5 minutes |
| `"github"` | `X-Hub-Signature-256` | none, because GitHub doesn't sign the time |

You always name the service. The sender chooses the headers, so they can't decide which rules apply.

**The same message can come twice.** Stripe sends a message again when your answer is late or lost. Save the `id` of each one in your [database](database.md), and do nothing the second time.

## Who may call: `allow origin`

A website in a browser may only call your service when you say so. `allow origin` names that site, next to the permits, and covers every route:

```quill,ignore
bring web
allow origin "https://kopsala.app"

route GET "/hello"
  respond 200, "Hello"
```

The browser sends an `Origin` header. When it matches, Quill adds `Access-Control-Allow-Origin` on the answer. An `OPTIONS` preflight gets `204` with the CORS headers, with no route of your own. Write `allow origin "*"` only when every site may call. A brought file can't write `allow origin`; it belongs on the program you run.

`allow` is rust, like `permit`.

## When something goes wrong

Quill answers some requests by itself:

- A path no route has gets `404`.
- A path a route has, with another method, gets `405`.
- A body larger than 1 MB gets `413`, and your route doesn't run.
- A request whose body takes more than 30 seconds to arrive gets `408`.
- When the server is full, a request gets `503`. See [Workers](#workers) below.
- A route that stops with a problem, like dividing by zero, gets `500`, and the problem is shown where the server was started, with its line. The server keeps answering other requests.
- A route that works for more than 30 seconds gets `500` too. See [How long a route may work](#how-long-a-route-may-work) below.

## How the server runs

Many requests are answered at once, so a route that [`ask`](ai.md)s a model or [`fetch`](http.md)es another service doesn't make every other visitor wait. Each request gets one log line, without the query (a query can hold a token):

```text
POST /bookings 201 12ms
GET /hello/Amina 200 1ms
```

The server listens on port 8080. Set the setting `PORT` to use another one, like `PORT=3000 quill run desk.quill`. If that port is already taken, Quill names a free one you can use, like `PORT=49152`.

### Workers

A worker answers one request from start to finish, then takes the next one. Think of the cashiers in a shop: while every cashier is busy, the next customer waits in line.

Quill starts eight workers for each core of the computer, at least 32 and at most 256. The first line says how many: a computer with 15 cores gets `with 120 workers`.

How many you need depends on how long your routes take. A route that only works things out answers in about a millisecond, so even 32 workers answer thousands of requests a second. A route that `ask`s a model can wait ten seconds, and holds its worker the whole time. If your service has many of those, start it with more workers by setting `QUILL_WORKERS`:

```text
QUILL_WORKERS=400 quill run desk.quill
```

`QUILL_WORKERS` is a whole number from 1 to 1024. Workers don't make a route faster. They let more slow routes wait at the same time.

When every worker is busy, a request waits in line. The line holds as many requests as there are workers. When the line is full too, Quill doesn't make the next caller wait without end: it answers `503` at once, with the header `Retry-After: 1`, which means "try again in a second":

```text
The server is busy: all 120 workers are answering, and 120 more requests are waiting.
Try again in a moment.
```

The log shows the `503`, and the first time, it says how to answer more:

```text
Every worker was busy, so a request was answered 503.
To answer more at once, start the server with more workers, like QUILL_WORKERS=240.
GET /bookings 503 0ms
```

A phone app or a website that gets `503` should wait a moment and send the request again.

### How long a route may work

A loop that never ends would hold its worker forever. So Quill stops a route that has worked for more than 30 seconds without answering. The caller gets `500`, the log says why, and the worker goes back to answering other requests:

```text
Problem on line 4 of desk.quill:

      for i in 1..1000000000000
      ^^^^^^^^^^^^^^^^^^^^^^^^^
This route worked for more than 30 seconds and hadn't finished, so Quill stopped it.
A loop may not be ending. Give the loop an end, or allow longer, like QUILL_ROUTE_SECONDS=60.
GET /report 500 30001ms
```

Only the route's own work counts. Time spent **waiting**, for a model to answer an `ask`, for another service to answer a `fetch`, or for a file or the database, doesn't. A route that waits 40 seconds for a model and then answers is fine.

To allow longer, set `QUILL_ROUTE_SECONDS`, a whole number from 1 to 3600:

```text
QUILL_ROUTE_SECONDS=120 quill run desk.quill
```

### Slow callers

Some callers are slow: a phone with a weak signal, or someone who opens a connection and sends nothing, to keep your server busy on purpose. Neither holds a worker. Quill reads the whole request first and only then gives it to a worker, so the cashier never waits for a customer who is still looking for their money.

A body has 30 seconds to arrive, and then the caller gets `408`. A connection that asks nothing for 75 seconds is closed.

The same goes for the way back. A caller that stops receiving its answer for 30 seconds is disconnected. A long answer may take longer, as long as it keeps moving at 8 KB a second or more.

### Stopping the server

Press Ctrl+C, and the server stops taking new requests, finishes the ones it has, and ends:

```text
Stopping. Finishing 2 requests first. Press Ctrl+C again to stop now.
POST /bookings 201 840ms
GET /report 200 1210ms
Stopped.
```

So nobody is cut off in the middle of a booking when you put a new version online. It waits for at most 30 seconds. systemd, Docker and hosting services ask a program to stop in a way Quill understands too, and get the same careful ending.

## Chance in a route

[Chance](chance.md) tools work inside a route the same way they do in a plain program. Leave `seed` out so each request gets a fresh draw. `hash` is always the same for the same text, which is handy for a token or a fingerprint:

```quill,ignore
bring web

route GET "/draw"
  names = list "Amina", "Omar", "Sola"
  ticket = random 1..1000
  winner = pick from names
  respond 200, record ticket = ticket, winner = winner

route GET "/code/{secret}"
  respond 200, hash secret
```

`GET /draw` answers a new ticket and winner each time. `GET /code/desk-key` answers the same 64 hex letters every time. The [draw](https://github.com/Ngwangshalom/Quill/tree/main/examples/draw) example shows the same tools with `seed` and checks.

## Putting it together

Routes can use everything else in Quill: functions, types, money, [chance](chance.md), [files](permits.md), [other services](http.md), and [AI models](ai.md). Here a booking desk works out the deposit:

```quill,ignore
bring web

type Booking
  venue: text
  guests: number where 1..500
  fee: USD

fn deposit(booking: Booking) -> USD
  return round 20% of booking.fee to cents

say "The booking desk is open."

route POST "/quote"
  booking = request.body as Booking
    on Invalid -> respond 400, "Send a venue, guests from 1 to 500, and a fee."
  respond 200, "The deposit is {deposit(booking)}."
```

The lines outside routes run once, when the program starts. Then Quill serves the routes.

## A service in several files

One file is fine for a few routes. A real service has many, and they're easier to find when each part of the business has its own folder with three files:

- `types.quill` says what the data looks like.
- `rules.quill` holds the decisions, as functions with their own tests.
- `routes.quill` reads requests, calls the rules, and responds.

```text
server.quill
bookings/
  types.quill
  rules.quill
  routes.quill
```

```quill,ignore,file=bookings/types.quill
type Booking
  venue: text
  guests: number where 1..500
```

```quill,ignore,file=bookings/rules.quill
bring "types.quill"

--- example: seats_left(Booking venue = "Hall", guests = 120) == 380
fn seats_left(booking: Booking) -> number
  return 500 - booking.guests
```

```quill,ignore,file=bookings/routes.quill
bring web
bring "rules.quill"

route POST "/bookings"
  booking = request.body as Booking
    on Invalid -> respond 400, "That isn't a booking."
  respond 201, record seats_left = seats_left(booking)
```

```quill,ignore,file=server.quill
bring web
bring "bookings/routes.quill"
allow origin "https://kopsala.app"

route GET "/health"
  respond 200, "ok"
```

`quill run server.quill` serves every route: `/health` from `server.quill`, and `/bookings` from `bookings/routes.quill`. `quill test bookings` runs the examples in the rules.

Three things to know:

- **Each file that writes `route` says `bring web`**, and so does the file you run. A reader of any file sees that it serves requests.
- **Permits and `allow origin` stay in the file you run.** A brought file can't give itself permits, so everything the service may touch is listed in one place.
- **Each method and path has one route**, across every file. Two `route GET "/health"` lines are a mistake, and Quill names the file of the first.

## Growing your service

A first service fits in one file. As it grows, add one idea at a time, in this order:

1. **Rules in functions.** Work out prices, checks and decisions in plain `fn`s, and prove them with `--- example:` lines ([Testing](testing.md)). A route then only reads the request, calls a function, and responds.
2. **Split into files.** Give each part of the business a folder with its types, rules and routes, as [above](#a-service-in-several-files), and [bring](bring.md) them into the file you run.
3. **Files and settings.** Read a config file or a secret with [permits](permits.md). The permits go in the file you run, never in a brought file.
4. **Other services.** Call a payment service or a rates API with [`bring http`](http.md).
5. **AI.** Ask a model with [`bring ai`](ai.md), and read its answer as a type with `ask ... as Review`, the same way a request body is read with `as`.

A service keeps its data only while it runs, unless it saves it somewhere. The next chapter, [Saving Data in a Database](database.md), shows how to keep it in a SQLite database with `bring db`, and [Putting It Online](online.md) shows how to serve it to the world.

## Common mistakes

A program has to bring the module:

```quill,error
route GET "/hello"
  respond 200, "Hello"
```

```output
Problem on line 1 of example.quill:

    route GET "/hello"
          ^^^^^^^^^^^^
route is part of Quill's web module, which this program doesn't bring.
Add bring web at the top, so a reader sees that the program serves requests.

Did you mean:  bring web
```

A route has to respond on every path:

```quill,error
bring web

route GET "/hello"
  say "Someone said hello."
```

```output
Problem on line 3 of example.quill:

    route GET "/hello"
          ^^^^^^^^^^^^
GET /hello has to respond on every path.
End each path with respond, like respond 200, "OK".

Did you mean:  respond 200, "OK"
```

A route answers with `respond`, not `return`:

```quill,error
bring web

route GET "/hello"
  return "Hello"
```

```output
Problem on line 4 of example.quill:

      return "Hello"
      ^^^^^^
A route answers with respond, not return.
respond gives the status and what to send, like respond 200, booking.

Did you mean:  respond 200, "OK"
```

`QUILL_WORKERS` has to be a whole number from 1 to 1024. `QUILL_WORKERS=lots` stops the server before it starts:

```text
QUILL_WORKERS is "lots", which isn't a number of workers Quill can start.
Use a whole number from 1 to 1024, like QUILL_WORKERS=200.
```

A service that `signed_by` doesn't know is found before the program runs:

```quill,error
bring web

route POST "/paid"
  when
    signed_by(request, "strip", "whsec_test") -> respond 200, "Thank you."
    else -> respond 400, "This isn't from Stripe."
```

```output
Problem on line 5 of example.quill:

        signed_by(request, "strip", "whsec_test") -> respond 200, "Thank you."
                           ^^^^^^^
signed_by doesn't know the service "strip".
It checks messages from "stripe" and "github", like signed_by(request, "stripe", secret).

Did you mean:  "stripe"
```

Don't write the real secret in the program, as this example does. Keep it in a [setting](permits.md).

A route's method is written in capitals:

```quill,error
bring web

route post "/bookings"
  respond 201, "made"
```

```output
Problem on line 3 of example.quill:

    route post "/bookings"
          ^^^^
A route's method is written in capitals, like POST.

Did you mean:  POST
```

## Try it

1. Write a route `GET "/hello/{name}"` and open it in your browser with your own name.
2. Add `route GET "/time"` that responds with any text you like, and a request to a path you didn't write. Look at the `404`.
3. Write a `type Student` with `score: number where 0..100`, and a `POST "/students"` route that reads the body `as Student`. Send a score of `120` with a tool like `curl -X POST localhost:8080/students -d '{"name": "Amina", "score": 120}'`.
4. Respond with a list of records, and see the JSON your browser shows.
5. Add `GET "/draw"` with `random` and `pick from`, hit it twice, and check the answers change. Then add `GET "/code/{secret}"` with `hash` and check the same secret always gives the same letters.
6. Start your service with `QUILL_WORKERS=2` and read the first line. Then start it without the setting and see how many workers your computer gets.
7. Run the `signed_by` example with `STRIPE_SECRET=whsec_test`, and send it `curl -X POST localhost:8080/stripe -d '{"id": "evt_1"}'`. It has no signature, so the answer is `400`.
8. Write a route with a loop from 1 to 1000000000000, start the service with `QUILL_ROUTE_SECONDS=2`, and call the route. Read the log.
