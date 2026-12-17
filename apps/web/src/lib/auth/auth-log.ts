// What the auth code logs about a failed database call: the kind of error,
// its code and the query, never its parameters (they hold tokens and keys).

const DROPPED = new Set([`params`, `parameters`, `values`, `detail`, `token`, `cookie`, `headers`, `body`])

/** An error's message without the parameter list a query error appends, nor
 *  a constraint's `(column)=(value)` detail. */
export function scrubbedMessage(message: string): string {
  return message.replace(/\n?params:[\s\S]*$/, ``).replace(/\(([^()]*)\)=\([^()]*\)/g, `($1)=(…)`)
}

/** A copy of `err` that carries no parameters, down its causes. */
export function scrubbedError(err: unknown, depth = 0): Error | undefined {
  if (err === undefined || err === null) return undefined
  if (!(err instanceof Error)) return new Error(typeof err === `string` ? scrubbedMessage(err) : `non-error thrown`)
  const copy = new Error(scrubbedMessage(err.message), depth < 4 && `cause` in err ? { cause: scrubbedError(err.cause, depth + 1) } : undefined)
  copy.name = err.name
  for (const key of [`code`, `query`, `routine`, `table`, `constraint`, `status`, `statusCode`] as const) {
    const value = (err as unknown as Record<string, unknown>)[key]
    if (typeof value === `string` || typeof value === `number`) Object.assign(copy, { [key]: value })
  }
  copy.stack = err.stack ? `${copy.name}: ${copy.message}\n${err.stack.split(`\n`).filter((line) => /^\s+at /.test(line)).join(`\n`)}` : undefined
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

/** One line of the auth library's log. */
export function authLogLine(level: string, message: string, args: unknown[]): string {
  const text = scrubbedMessage(message)
  return args.length > 0 ? `[better-auth][${level}] ${text} ${JSON.stringify(plain(args, 0))}\n` : `[better-auth][${level}] ${text}\n`
}
