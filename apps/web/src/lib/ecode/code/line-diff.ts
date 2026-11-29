// #EXP-2226 (pure): which lines of `b` are unchanged from `a` (Myers' O(ND)
// diff on interned lines, common head and tail trimmed first). Blame's one
// primitive: `matches[j]` = the line of `a` that line j of `b` came from,
// -1 = added in `b`. Past `maxEdits` the files count as rewritten (no
// matches), which bounds a hostile pair's cost.

export function lineMatches(a: readonly string[], b: readonly string[], maxEdits = 4000): Int32Array {
  const matches = new Int32Array(b.length).fill(-1)
  let head = 0
  while (head < a.length && head < b.length && a[head] === b[head]) {
    matches[head] = head
    head++
  }
  let tail = 0
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) {
    matches[b.length - 1 - tail] = a.length - 1 - tail
    tail++
  }
  const ids = new Map<string, number>()
  const intern = (s: string) => {
    let id = ids.get(s)
    if (id === undefined) ids.set(s, (id = ids.size))
    return id
  }
  const A = Int32Array.from(a.slice(head, a.length - tail), intern)
  const B = Int32Array.from(b.slice(head, b.length - tail), intern)
  const n = A.length
  const m = B.length
  if (n === 0 || m === 0) return matches
  const max = Math.min(n + m, maxEdits)
  const offset = max + 1
  const v = new Int32Array(2 * max + 3)
  const trace: Int32Array[] = []
  let found = -1
  for (let d = 0; d <= max; d++) {
    trace.push(v.slice())
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[offset + k - 1]! < v[offset + k + 1]!) ? v[offset + k + 1]! : v[offset + k - 1]! + 1
      let y = x - k
      while (x < n && y < m && A[x] === B[y]) {
        x++
        y++
      }
      v[offset + k] = x
      if (x >= n && y >= m) {
        found = d
        break
      }
    }
    if (found >= 0) break
  }
  if (found < 0) return matches
  // Walk back through the trace, recording the diagonal (unchanged) runs.
  let x = n
  let y = m
  for (let d = found; d >= 0; d--) {
    const vd = trace[d]!
    const k = x - y
    let prevK: number
    if (d === 0) prevK = 0
    else prevK = k === -d || (k !== d && vd[offset + k - 1]! < vd[offset + k + 1]!) ? k + 1 : k - 1
    const prevX = d === 0 ? 0 : vd[offset + prevK]!
    const prevY = prevX - prevK
    const startX = d === 0 ? 0 : prevK === k + 1 ? prevX : prevX + 1
    const startY = startX - k
    while (x > startX && y > startY) {
      x--
      y--
      matches[head + y] = head + x
    }
    x = prevX
    y = prevY
  }
  return matches
}
