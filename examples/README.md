# Examples

Small Quill projects, each in its own folder. Run them from the top of the repository.

| Folder | What it shows | Run it |
|---|---|---|
| [events](events) | A venue booking system split across files: types with ranges, `bring`, money, failures, contracts and tests | `quill run examples/events/main.quill` |
| [myapi](myapi) | A first web service with JSON orders, and a Dockerfile for hosting it on Render, Railway or Fly.io | `cd examples/myapi && quill run server.quill` |
| [gate](gate) | Headers, `allow origin`, and a secret route: who may call, and who may open the vault | `quill run examples/gate/server.quill` |
| [draw](draw) | Chance tools: a seeded ticket draw with checks, and a live web draw with `random`, `pick from`, and `hash` | `quill run examples/draw/draw.quill` · `quill run examples/draw/server.quill` |
| [places](places) | `bring math`: the kilometres between two map pins, with the haversine formula and checks | `quill run examples/places/distance.quill` |
| [school](school) | A class report with no counters: `count of`, `average`, `sorted by` and `where`, with checks | `quill run examples/school/report.quill` |
| [invoices](invoices) | Ledger, invoices and payments for a studio: choices for status and method, failures with reasons, exact VAT, discounts and late fees, transactions that guard against two payments at once, and a report built with `sum ... by`, `count ... by` and `first of` | `quill run examples/invoices/demo.quill` · `quill run examples/invoices/server.quill` |
| [rewards](rewards) | A monthly prize draw as a small private service: a route behind a secret key, entries from points and levels, a ticket that finds its winner, and answers that say which field to fix | `REWARDS_KEY=desk-key quill run examples/rewards/server.quill` |
| [reviews](reviews) | A web service that reads JSON, asks a model to rate it with `ask ... as Rating`, and answers with JSON | `ANTHROPIC_API_KEY=... quill run examples/reviews/server.quill` |

Test them all with `quill test examples`.
