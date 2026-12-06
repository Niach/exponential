#!/usr/bin/env bun
// #EXP-2514: the iOS fast reader, patched into UniFFI's Swift binding.
//   bun apps/desktop/crates/domain-ffi/gen-fast-swift.ts   (generate-bindings.sh runs it)
//
// UniFFI's Swift calls cross C directly (a no-op export: ~0.1 µs on the
// simulator); what costs is its reader: every lift wraps the returned buffer
// in a `Data`, and every integer and string is copied out through
// `Data.copyBytes(to:from:)` (50 rows out: ~45 µs). This swaps the reader
// for a raw pointer over the RustBuffer (same bytes, same bounds checks, same
// errors) and decodes strings straight from it; the writer reserves its
// buffer once. Same encoding as UniFFI; only the Swift-side copies change.
// Fails loudly when UniFFI's template changes under it.
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"

const FILE = join(import.meta.dir, "bindings/swift/ExponentialDomainFFI.swift")
let src = readFileSync(FILE, "utf8")
const MARK = "// #EXP-2514: the fast reader (gen-fast-swift.ts)."
if (src.includes(MARK)) throw new Error("already patched: regenerate the binding first")

const replace = (from: string | RegExp, to: string, count?: number) => {
  const hits = typeof from === "string" ? src.split(from).length - 1 : (src.match(new RegExp(from, "g")) ?? []).length
  if (hits === 0 || (count !== undefined && hits !== count)) {
    throw new Error(`gen-fast-swift: ${String(from).slice(0, 60)} matched ${hits}×: UniFFI's template changed`)
  }
  src = typeof from === "string" ? src.split(from).join(to) : src.replace(new RegExp(from, "g"), to)
}

// 1. The reader: a pointer over the RustBuffer instead of a `Data`.
const helpersStart = src.indexOf("fileprivate func createReader(data: Data)")
const helpersEnd = src.indexOf("// Define writer functionality.")
if (helpersStart < 0 || helpersEnd < helpersStart) throw new Error("gen-fast-swift: reader helpers not found")
src = `${src.slice(0, helpersStart)}${MARK}
// Public: a public converter's \`read(from:)\` takes it (UniFFI's tuple was).
#if swift(>=5.8)
@_documentation(visibility: private)
#endif
public struct UniffiReader {
    let base: UnsafeRawPointer?
    let count: Int
    var offset: Int = 0
}

fileprivate func createReader(rustBuffer: RustBuffer) -> UniffiReader {
    UniffiReader(base: rustBuffer.data.map(UnsafeRawPointer.init), count: Int(rustBuffer.len))
}

// Reads an integer at the current offset, in big-endian order, and advances
// the offset on success. Throws if reading the integer would move the
// offset past the end of the buffer.
@inline(__always)
fileprivate func readInt<T: FixedWidthInteger>(_ reader: inout UniffiReader) throws -> T {
    let end = reader.offset + MemoryLayout<T>.size
    guard end <= reader.count, let base = reader.base else {
        throw UniffiInternalError.bufferOverflow
    }
    let value = base.loadUnaligned(fromByteOffset: reader.offset, as: T.self)
    reader.offset = end
    return T(bigEndian: value)
}

// Reads an arbitrary number of bytes.
fileprivate func readBytes(_ reader: inout UniffiReader, count: Int) throws -> Array<UInt8> {
    let end = reader.offset + count
    guard count >= 0, end <= reader.count else {
        throw UniffiInternalError.bufferOverflow
    }
    defer { reader.offset = end }
    guard count > 0, let base = reader.base else { return [] }
    return Array(UnsafeRawBufferPointer(start: base + reader.offset, count: count))
}

// Reads a UTF-8 string of \`count\` bytes straight from the buffer.
fileprivate func readString(_ reader: inout UniffiReader, count: Int) throws -> String {
    let end = reader.offset + count
    guard count >= 0, end <= reader.count else {
        throw UniffiInternalError.bufferOverflow
    }
    defer { reader.offset = end }
    guard count > 0, let base = reader.base else { return String() }
    return String(decoding: UnsafeRawBufferPointer(start: base + reader.offset, count: count), as: UTF8.self)
}

// Reads a float at the current offset.
fileprivate func readFloat(_ reader: inout UniffiReader) throws -> Float {
    return Float(bitPattern: try readInt(&reader))
}

// Reads a float at the current offset.
fileprivate func readDouble(_ reader: inout UniffiReader) throws -> Double {
    return Double(bitPattern: try readInt(&reader))
}

// Indicates if the offset has reached the end of the buffer.
fileprivate func hasRemaining(_ reader: UniffiReader) -> Bool {
    return reader.offset < reader.count
}

${src.slice(helpersEnd)}`

replace("inout (data: Data, offset: Data.Index)", "inout UniffiReader")
replace("var reader = createReader(data: Data(rustBuffer: buf))", "var reader = createReader(rustBuffer: buf)", 1)
replace(
  "return String(decoding: try readBytes(&buf, count: Int(len)), as: UTF8.self)",
  "return try readString(&buf, count: Int(len))",
  1,
)

// 2. The writer: one allocation for a typical argument list.
replace(
  "fileprivate func createWriter() -> [UInt8] {\n    return []\n}",
  "fileprivate func createWriter() -> [UInt8] {\n    var writer: [UInt8] = []\n    writer.reserveCapacity(256)\n    return writer\n}",
  1,
)

if (src.includes("(data: Data, offset: Data.Index)")) throw new Error("gen-fast-swift: a Data reader is left")
writeFileSync(FILE, src)
console.log("gen-fast-swift: patched", FILE)
