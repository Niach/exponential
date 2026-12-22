# Values, Decimal numbers, typing, totality and the CEL stdlib

> Generated from docs/spec/apps.md Part I (A5) (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A5. Values, typing, totality (`express-values.json`, `express-check.json`)

### A5.1 Values

| type | runtime | JSON form | notes |
|---|---|---|---|
| `Int` | i64 | number | overflow = `overflow` |
| `Dec`, `Money` | mantissa i128 + scale 0..18, \|m\| < 10^38 | string `"12.50"` | exact or HALF_UP, A5.2 |
| `Text` | UTF-8, ≤ 1 MiB | string | `size` counts code points |
| `Bool` | bool | boolean | |
| `Date` | days since 1970-01-01, years 1..9999 | `"2026-12-02"` | |
| `DateTime` | ms since the epoch, UTC | `"2026-12-02T10:00:00.000Z"` | no zones; local dates take an explicit offset |
| `enum(…)` | symbol | string | bare names resolve against the expected enum |
| `Ref<K>` | record id (32 lowercase hex) | string | reading a field dereferences it in the transaction's state; gone = `dangling` |
| `List<T>` | ≤ its bound | array | every list has a static bound (A5.3) |
| `T?` | T or null | value or null | a null reaching a `T` position = `null` at run time |
| `File` | `{hash, name, mime, size}` | object | a handle; bytes never enter the interpreter except `encode` blobs (A6.5) |
| record value | fields | object | `List<Line>` embeds values without ids |

### A5.2 Numbers (the one change for format 6 CEL)

No doubles anywhere. `1` is an Int, `1.5` a Dec. `+ - *` on Int stay Int (checked); any Dec operand makes a Dec. Dec `+ -` keep the larger scale; `*` adds scales, rounding HALF_UP to 18 past it; `/` always yields a Dec: the quotient rounded HALF_UP at scale 18, then trailing zeros stripped down to `max(scale a, scale b)` (`7 / 2` = `3.5`, `10.00 / 4` = `2.50`, `1 / 3` = `0.333333333333333333`). `round(x, n)` is HALF_UP (ties away from zero) to exactly scale `n`. Equality and order are numeric across Int and Dec; `text(dec)` writes exactly `scale` decimals, no exponent. Division by zero = `divisionByZero`; a result outside the range = `overflow`. Every case is in `express-values.json` `decimalCases`.

### A5.3 Typing and totality (the checker, on the IR)

- **Typing:** every name resolves (records, fields, fns, ports, ops, params, lets); every CEL expression has one type; `require`, `if`, `where`, invariants and `ensures` are Bool; `set`/`insert`/`update` values match the field; `insert` gives every field without a default that is not optional; `id` and computed fields are read-only; a computed field read off a record value (an embedded record, a fn param of a kind type) = `computedNeedsRef`, and one is never `unique` nor a transition's field; a `Ref<K>` is accepted where `K` is expected (deref) and `T?` where `T` is (null fails at run time); an effect op's result cannot be used.
- **Totality:** no recursion (fns, actions and `app` ports form DAGs; fns and computed fields form one DAG over calls and computed reads, through `Ref`s too); `for` only over lists with a static bound (a field's `max`, a query's `limit` ≤ 100 000, a port op's `maxItemsArg` given as an Int literal ≤ its `maxItems` (`boundArg`), a literal, `map`/`filter` keep the bound, `+` adds bounds); `for` nests at most 4 deep; a computed read costs its expression (a computed `where` or `orderBy` key: limit × it); the static worst-case cost of an action is ≤ the fuel cap (10 000 000); the runtime still counts fuel as a backstop (`fuel`).
- Error codes and the cases are `express-check.json` (`typeCases`, `totalityCases`); every refusal names the code and the IR path (`/actions/issue/steps/3/expr`).

### A5.4 The CEL stdlib, engine 1

The format 6 subset (`packages/exponential-ui/src/cel.ts`) without `now()`/`today()` (time is an input) and with doubles replaced by Int/Dec, plus: `dec`, `int`, `money`, `sum`, `distinct`, `l.fold(x, acc, init, body)`, `l.groupBy(x, key)` (groups in first-occurrence order), `l.sortBy(x, key)` (stable, then id), `join`, `replace`, `fill`, `formatDate` (tokens `yyyy yy MM dd HH mm ss SSS`, no locale names), `encode(text, charset)` (`utf-8`, `windows-1252`, `iso-8859-1`; returns a `File` blob), `startsWith`, `endsWith`, `contains`, `lower`/`upper` (ASCII only: Unicode tables vary by version), `year`/`month`/`day`, `dateAdd`, `dateDiff`, `streak(dates, today, grace?)` (#VAPP-359), `date(dt, offsetMinutes)`, `??`. Signatures and cases: `express-values.json` `stdlib`, `celCases`.
