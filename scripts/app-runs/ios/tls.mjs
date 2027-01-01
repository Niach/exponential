// HTTPS with HTTP/2 in front of the web server (5215 -> 5213), as a server
// behind a proxy has it. Certificate and key are made for the run.
//   node tls.mjs <certificate> <key>     TLS_HTTP1=1: HTTP/1.1 only
import { appendFileSync, readFileSync } from "node:fs"
import { Agent, request } from "node:http"
import { createSecureServer } from "node:http2"
import { createServer } from "node:https"

const [cert, key] = process.argv.slice(2).map((path) => readFileSync(path))
const agent = new Agent({ keepAlive: true })
const hopByHop = new Set([`connection`, `keep-alive`, `transfer-encoding`, `upgrade`, `proxy-connection`])
const plain = (headers) => Object.fromEntries(Object.entries(headers).filter(([name]) => !name.startsWith(`:`) && !hopByHop.has(name)))

// TLS_LOG: what comes in, what is answered and what the app gives up, by path.
let count = 0
const sessions = new Map()
const note = (...parts) => process.env.TLS_LOG && appendFileSync(process.env.TLS_LOG, `${new Date().toISOString().slice(11, 23)} ${parts.join(` `)}\n`)
const connection = (req) => {
  const s = req.stream?.session ?? req.socket
  if (!sessions.has(s)) sessions.set(s, sessions.size + 1)
  return `c${sessions.get(s)}/${req.httpVersion}`
}

const handle = (req, res) => {
  const id = ++count, url = new URL(req.url, `https://localhost`)
  note(`in`, id, connection(req), url.pathname, url.searchParams.get(`offset`) ?? `-`, url.searchParams.get(`live`) ?? `-`)
  const headers = { ...plain(req.headers), host: `localhost:5214` }
  const up = request({ host: `127.0.0.1`, port: 5213, method: req.method, path: req.url, headers, agent }, (answer) => {
    note(`out`, id, answer.statusCode)
    res.writeHead(answer.statusCode, plain(answer.headers))
    answer.pipe(res)
    answer.on(`error`, () => res.destroy?.())
  })
  up.on(`error`, () => {
    if (!res.headersSent) res.writeHead(502)
    res.end()
  })
  res.on(`close`, () => {
    note(res.writableFinished ? `end` : `gone`, id)
    up.destroy()
  })
  req.pipe(up)
}
const server = process.env.TLS_HTTP1 ? createServer({ cert, key }, handle) : createSecureServer({ cert, key, allowHTTP1: true }, handle)
server.on(`sessionError`, () => {})
server.listen(5215, `localhost`)
