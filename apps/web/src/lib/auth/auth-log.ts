// What the auth code logs about a failed database call: the kind of error,
// its code and the query, never its parameters (they hold tokens and keys).

const DROPPED = new Set([`params`, `parameters`, `values`, `detail`, `token`, `cookie`, `headers`, `body`])

/** An error's message without the parameter list a query error appends, nor
 *  a constraint's `(column)=(value)` detail. */
export function scrubbedMessage(message: string): string {
  return message
    .replace(/\n?params:[\s\S]*$/, ``)
    .replace(/\(([^()]*)\)=\([^()]*\)/g, `($1)=(…)`)
    .replace(/((?:invalid input|out of range|unrecognized|invalid value)[^:"\n]*): "(?:[^"\\]|\\.)*"/g, `$1: "…"`)
}

// What stays of an error for finding the problem: never a value.
const KEPT = [`code`, `errno`, `syscall`, `address`, `port`, `severity`, `hint`, `query`, `routine`, `schema`, `table`, `column`, `constraint`, `status`, `statusCode`] as const

/** A copy of `err` that carries no parameters, down its causes. */
export function scrubbedError(err: unknown, depth = 0): Error | undefined {
  try {
    return scrubbedErrorOf(err, depth)
  } catch {
    return new Error(`[scrub failed]`)
  }
}

function scrubbedErrorOf(err: unknown, depth: number): Error | undefined {
  if (err === undefined || err === null) return undefined
  if (!(err instanceof Error)) return new Error(typeof err === `string` ? scrubbedMessage(err) : `non-error thrown`)
  const copy = new Error(typeof err.message === `string` ? scrubbedMessage(err.message) : `[scrub failed]`, depth < 4 && `cause` in err ? { cause: scrubbedError(err.cause, depth + 1) } : undefined)
  copy.name = err.name
  for (const key of KEPT) {
    const value = (err as unknown as Record<string, unknown>)[key]
    if (typeof value === `string` || typeof value === `number`) Object.assign(copy, { [key]: value })
  }
  const first = err instanceof AggregateError ? (err.errors as unknown[])[0] : undefined
  if (first instanceof Error) {
    const entry = scrubbedError(first, depth + 1)!
    if (!copy.message) copy.message = `${entry.name}: ${entry.message}`
    Object.assign(copy, { first: { name: entry.name, message: entry.message, ...Object.fromEntries(KEPT.flatMap((key) => (key in entry ? [[key, (entry as unknown as Record<string, unknown>)[key]]] : []))) } })
  }
  copy.stack = typeof err.stack === `string` ? `${copy.name}: ${copy.message}\n${err.stack.split(`\n`).filter((line) => /^\s+at /.test(line)).join(`\n`)}` : undefined
  return copy
}

function plain(value: unknown, depth: number): unknown {
  if (value instanceof Error) {
    const err = scrubbedError(value)!
    const fields = Object.fromEntries(Object.entries(err).filter(([key]) => key !== `stack`))
    return { name: err.name, message: err.message, ...fields, ...(err.cause ? { cause: plain(err.cause, depth + 1) } : {}) }
  }
  if (typeof value === `string`) return scrubbedMessage(value)
  if (value === null || typeof value !== `object` || depth > 6) return value
  if (Array.isArray(value)) return value.map((item) => plain(item, depth + 1))
  return Object.fromEntries(Object.entries(value).filter(([key]) => !DROPPED.has(key)).map(([key, item]) => [key, plain(item, depth + 1)]))
}

/** Every string in `value` without query values; `params` keys dropped. */
export function scrubbedDeep(value: unknown, depth = 0): unknown {
  try {
    return scrubbedDeepOf(value, depth)
  } catch {
    return `[scrub failed]`
  }
}

function scrubbedDeepOf(value: unknown, depth: number): unknown {
  if (typeof value === `string`) return scrubbedMessage(value)
  if (value instanceof Error) return scrubbedError(value)
  if (value === null || typeof value !== `object` || depth > 8) return value
  if (Array.isArray(value)) return value.map((item) => scrubbedDeep(item, depth + 1))
  return Object.fromEntries(Object.entries(value).filter(([key]) => key !== `params` && key !== `parameters`).map(([key, item]) => [key, scrubbedDeep(item, depth + 1)]))
}

/** One line of the auth library's log. */
export function authLogLine(level: string, message: string, args: unknown[]): string {
  const text = scrubbedMessage(message)
  if (args.length === 0) return `[better-auth][${level}] ${text}\n`
  let rest: string
  try {
    rest = JSON.stringify(plain(args, 0))
  } catch {
    rest = `"[scrub failed]"`
  }
  return `[better-auth][${level}] ${text} ${rest}\n`
}
