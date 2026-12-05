# Dates and Times

Bookings happen on a day. Offers end at a moment. A reminder goes out two hours before a show. Business software is full of dates and times, and they are easy to get wrong: a show at 20:00 in Dubai is at 16:00 in London, and "one month after 31 January" isn't the 31st of anything.

Quill has two kinds for this:

- A **date** is a day on the calendar, like `2026-12-04`. It has no time of day and no time zone.
- A **time** is one moment, like `2026-12-04 18:30 Asia/Dubai`. It is shown in a time zone, but the moment is the same everywhere.

The examples in this chapter run on a fixed clock: 10:00 UTC on Friday 4 December 2026. Your own programs read the real clock.

## Today and now

```quill
say today
say now
say now in "Asia/Dubai"
```

```output
2026-12-04
2026-12-04 10:00 UTC
2026-12-04 14:00 Asia/Dubai
```

`today` is the date now and `now` is the time now, both in UTC. Add `in` and a time zone to get them somewhere else. A time zone is named by region and city, like `"Asia/Dubai"`, `"Europe/London"` or `"America/New_York"`. Quill has every time zone built in, and knows when each one changes its clocks.

`today` and `now` are Quill's own words, so they can't name a value. Call yours `start_date` or `opened_at`.

## Writing a date or a time

Write a date as year-month-day, and a time as the date, then the hour and minute:

```quill
opening = date "2026-12-20"
show = time "2026-12-05 20:00" in "Asia/Dubai"
say opening
say show
say show in "Europe/London"
```

```output
2026-12-20
2026-12-05 20:00 Asia/Dubai
2026-12-05 16:00 Europe/London
```

`time "2026-12-05 20:00" in "Asia/Dubai"` is 20:00 on a clock in Dubai. Without `in`, the time is in UTC. `show in "Europe/London"` is the same moment, shown on a London clock.

Quill checks a date or time written in your code before the program runs, so `date "2026-02-30"` is a mistake you see straight away.

## Parts of a date or a time

A date has a `year`, `month`, `day` and `weekday`. A time has those, and also an `hour`, `minute`, `second`, `zone`, and its `date`:

```quill
show = time "2026-12-05 20:00" in "Asia/Dubai"
say show.weekday
say show.hour
say show.date
say "Doors open at {show.hour}:00 on {show.weekday}."
```

```output
Saturday
20
2026-12-05
Doors open at 20:00 on Saturday.
```

The parts of a time are read in its own zone: `show.hour` is 20 because `show` is shown in Dubai.

## Moving a date or a time

A **duration** is a count and a unit: `3 days`, `2 weeks`, `1 month`, `90 minutes`. Add it to a date or a time, or take it away:

```quill
say today + 3 days
say today - 1 week
say date "2026-01-31" + 1 month
show = time "2026-12-05 20:00" in "Asia/Dubai"
say show - 2 hours
nights = 4
say today + nights days
```

```output
2026-12-07
2026-11-27
2026-02-28
2026-12-05 18:00 Asia/Dubai
2026-12-08
```

The units are `seconds`, `minutes`, `hours`, `days`, `weeks`, `months` and `years` (or `day`, `hour` and so on for one). Months and years follow the calendar: one month after 31 January is the last day of February. A date has no time of day, so it moves by days, weeks, months or years, not hours.

## How long between two

`days between` counts the whole days from one date to another. For times, count `hours`, `minutes` or `seconds` too:

```quill
say days between today and date "2026-12-25"
show = time "2026-12-05 20:00" in "Asia/Dubai"
say hours between now and show
```

```output
21
30
```

The answer is negative when the second value comes first. A part of a day or hour isn't counted: from 10:00 to 15:59 is 5 hours.

## Comparing

Dates and times can be compared, so `where`, `sorted by`, and `when` work on them. Two times are compared as moments, whatever zone they are shown in:

```quill
type Offer
  name: text
  ends: time

dinner = Offer name = "Dinner for two", ends = time "2026-12-06 22:00" in "Asia/Dubai"
brunch = Offer name = "Friday brunch", ends = time "2026-12-04 13:00" in "Asia/Dubai"
offers = list dinner, brunch

for offer in offers where ends > now
  say "{offer.name} ends {offer.ends.weekday} at {offer.ends.hour}:00."
when
  time "2026-12-04 14:00" in "Asia/Dubai" == now -> say "Same moment."
  else -> say "Different moments."
```

```output
Dinner for two ends Sunday at 22:00.
Same moment.
```

## Dates and times in JSON and databases

A field can be a `date` or a `time`, like `ends: time` above. JSON writes a date as `"2026-12-04"`, and a time with its offset from UTC, as `"2026-12-04T18:30:00+04:00"`, which every language reads. `as` reads them back:

```quill
type Show
  name: text
  starts: time

gala = "\{\"name\": \"Gala\", \"starts\": \"2026-12-05T20:00:00+04:00\"\}" as Show
  on Invalid -> say "That isn't a show."
say gala.starts
say gala.starts in "Asia/Dubai"
say json(gala)
```

```output
2026-12-05 16:00 UTC
2026-12-05 20:00 Asia/Dubai
{"name":"Gala","starts":"2026-12-05T16:00:00+00:00"}
```

Notice the first line. An offset like `+04:00` says *when* the moment is, but not *where*: many zones are four hours ahead of UTC. So a time read from JSON is shown in UTC. Use `in` to show it where your users are.

A [database](database.md) saves dates and times as the same text, so declare those columns `text`.

A date or time on its own can also be read from plain text, such as a form field: `field as date`.

## Testing with a fixed clock

A check that uses `today` gives a different answer tomorrow. To test it, fix the clock with the `QUILL_NOW` setting:

```text
QUILL_NOW=2026-12-04T10:00:00Z quill test shop.quill
```

`now` is then 10:00 UTC on 4 December 2026 in every run. That's how this book's examples run.

## Common mistakes

- **Adding hours to a date**, like `today + 2 hours`. A date has no time of day. Use a time: `now + 2 hours`.
- **Subtracting two dates**, like `end - start`. Say what to count: `days between start and end`.
- **Comparing a date with a time.** A date is a whole day, so it is neither before nor after a moment in it. Compare `moment.date` with the date.
- **A misspelled time zone.** Quill suggests the one you meant: `"Asia/Dubay"` → `"Asia/Dubai"`.
- **A part of a unit**, like `1.5 hours`. Durations count whole units, so write `90 minutes`.
- **Showing a time from JSON or a database without `in`.** It is the right moment, shown in UTC. Add `in "Asia/Dubai"` for people in Dubai.

## Try it

1. Say the date one week from today, and its weekday.
2. Say the time now in three cities: Dubai, London and New York.
3. A booking starts on `date "2026-12-24"` and lasts 3 nights. Say the date it ends.
4. Write `fn reminder(show: time) -> time` that gives back the moment two hours before the show, and check it with a doc example.
5. Make a list of three offers with `ends: time`, and say only those that end within the next 24 hours: `hours between now and ends`.
