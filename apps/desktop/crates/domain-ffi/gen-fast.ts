#!/usr/bin/env bun
// #EXP-2500: generates the Android fast transport next to UniFFI's binding.
//   bun apps/desktop/crates/domain-ffi/gen-fast.ts   (generate-bindings.sh runs it)
//
// UniFFI's Kotlin calls cross JNA with RustBuffer structs by value: a buffer
// alloc per argument, the call, a free, each a JNA crossing (~30-40 µs per
// export on the emulator). This reads UniFFI's OWN generated Kotlin (the
// `UniffiLib` FFI signatures and the public functions' converters) and emits:
//   * src/fast_gen.rs: one dispatch arm per top-level export, calling UniFFI's
//     own scaffolding symbol in-process (same lifting, same panics → errors);
//   * bindings/kotlin/.../DcFast.kt: `DcFast.<export>(…)`, the same signature,
//     writing the arguments with UniFFI's own converters into one direct
//     buffer and crossing ONCE through a primitive-only C call (fast.rs,
//     JNA direct mapping).
// Same encoding as UniFFI (its converters on both sides); only the crossing
// changes. Methods and constructors (DcCiPageIndex) stay on UniFFI.
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"

const HERE = import.meta.dir
const KT = join(HERE, "bindings/kotlin/at/exponential/domain/ffi/domain_ffi.kt")
const OUT_KT = join(HERE, "bindings/kotlin/at/exponential/domain/ffi/DcFast.kt")
const OUT_RS = join(HERE, "src/fast_gen.rs")
const src = readFileSync(KT, "utf8")

type Ffi = "RustBuffer.ByValue" | "Byte" | "Short" | "Int" | "Long" | "Float" | "Double" | "Unit"
const RS: Record<Ffi, string> = {
  "RustBuffer.ByValue": "RustBuffer", Byte: "i8", Short: "i16", Int: "i32", Long: "i64", Float: "f32", Double: "f64", Unit: "()",
}
const PUT: Record<string, string> = { Byte: "put", Short: "putShort", Int: "putInt", Long: "putLong", Float: "putFloat", Double: "putDouble" }
const GET: Record<string, string> = { Byte: "get", Short: "getShort", Int: "getInt", Long: "getLong", Float: "getFloat", Double: "getDouble" }

// 1. The FFI signatures (UniffiLib's `external fun`s).
const externs = new Map<string, { args: Ffi[]; ret: Ffi }>()
for (const m of src.matchAll(/external fun (uniffi_domain_ffi_fn_func_\w+)\(([^)]*?)uniffi_out_err: UniffiRustCallStatus,\s*\n\s*\): ([\w.]+)/g)) {
  const args = [...m[2].matchAll(/`\w+`: ([\w.]+)/g)].map((a) => a[1] as Ffi)
  for (const a of [...args, m[3]]) if (!(a in RS)) throw new Error(`${m[1]}: unsupported FFI type ${a}`)
  externs.set(m[1], { args, ret: m[3] as Ffi })
}

// 2. The public functions (top level, 4-space indented, with a body).
type Fn = { name: string; sig: string; sym: string; err: string | null; lowers: { conv: string; arg: string }[]; lift: string | null }
const fns: Fn[] = []
for (const m of src.matchAll(/^ {4}(?:@Throws\((\w+)::class\) )?fun `(\w+)`\((.*)\)(: .+)? \{\n([^]*?)\n {4}\}\n/gm)) {
  const body = m[5]
  const sym = body.match(/UniffiLib\.(uniffi_domain_ffi_fn_func_\w+)\(/)?.[1]
  if (!sym) continue
  const lowers = [...body.matchAll(/(FfiConverter\w+)\.lower\(`(\w+)`\)/g)].map((l) => ({ conv: l[1], arg: l[2] }))
  const lift = body.match(/return (FfiConverter\w+)\.lift\(/)?.[1] ?? null
  const err = body.match(/uniffiRustCallWithError\((\w+)\)/)?.[1] ?? null
  fns.push({ name: m[2], sig: `(${m[3]})${m[4] ?? ""}`, sym, err, lowers, lift })
}
if (fns.length !== externs.size) throw new Error(`${fns.length} functions vs ${externs.size} FFI symbols: the binding's shape changed`)
fns.sort((a, b) => a.sym.localeCompare(b.sym))

// The error enum's converter (`FfiConverterTypeDcError : FfiConverterRustBuffer<DcException>`).
const errConv = (exc: string) => {
  const c = src.match(new RegExp(`public object (FfiConverter\\w+) : FfiConverterRustBuffer<${exc}>`))?.[1]
  if (!c) throw new Error(`no converter for ${exc}`)
  return c
}

// The Kotlin half of the transport (fast.rs is the Rust half), emitted into DcFast.kt.
const RUNTIME = `
/**
 * The native half of the transport (domain-ffi's fast.rs): two C functions
 * taking primitives only, bound by JNA DIRECT mapping (no structs, no
 * reflection per call; measured equal to a JNI entry, #EXP-2500). Not JNI:
 * a JNI library binds to ONE class loader, and Robolectric's sandboxes
 * each load the app's classes again. The library is UniFFI's (the
 * libraryOverride [com.exponential.app.MobileNativeLibrary] sets).
 */
object DcFastNative {
    init {
        com.sun.jna.Native.register(
            DcFastNative::class.java,
            System.getProperty("uniffi.component.domain_ffi.libraryOverride") ?: "domain_ffi",
        )
    }

    @JvmStatic external fun domain_ffi_fast_call(id: Int, addr: Long, len: Int, cap: Int): Int

    @JvmStatic external fun domain_ffi_fast_take(addr: Long, cap: Int): Int
}

/**
 * One thread's frame. The arguments are written with the \\\`Fc…\\\` converters
 * (UniFFI's, over [FcString]) into [out], a heap buffer; one bulk copy puts
 * them into [wire], the direct buffer whose address crosses; the answer comes
 * back the same way. A frame that does not fit grows and is encoded again.
 */
class DcFastCall private constructor() {
    var out: java.nio.ByteBuffer = java.nio.ByteBuffer.allocate(INITIAL)
        private set
    private var wire: java.nio.ByteBuffer = java.nio.ByteBuffer.allocateDirect(INITIAL)
    private var addr = address(wire)

    /** A top-level string argument: its UTF-8 bytes after the frame's length. */
    fun string(v: String) = FcString.write(v, out)

    fun <T> buffer(conv: FfiConverterRustBuffer<T>, v: T) {
        val at = out.position()
        out.putInt(0)
        conv.write(v, out)
        out.putInt(at, out.position() - at - 4)
    }

    /** A length-prefixed answer's body. */
    fun skip(): java.nio.ByteBuffer = out.also { it.getInt() }

    fun readString(): String = FcString.read(out)

    @PublishedApi internal fun grow(size: Int) {
        val cap = maxOf(size, out.capacity() * 2)
        resize(cap)
    }

    /**
     * #ERR-45: a frame that grew past [KEEP] is let go after its call, so a
     * thread never keeps one big call's buffers. Every Dispatchers.IO thread
     * has its own frame; before this, each that once crossed a whole issue
     * pool or session index kept tens of MB of heap until the 256 MB heap
     * ran out.
     */
    @PublishedApi internal fun shrink() {
        if (out.capacity() > KEEP) resize(INITIAL)
    }

    private fun resize(cap: Int) {
        out = java.nio.ByteBuffer.allocate(cap)
        wire = java.nio.ByteBuffer.allocateDirect(cap)
        addr = address(wire)
    }

    @PublishedApi internal fun cross(id: Int, err: FfiConverterRustBuffer<out Exception>?) {
        val len = out.position()
        wire.clear()
        wire.put(out.array(), 0, len)
        var n = DcFastNative.domain_ffi_fast_call(id, addr, len, wire.capacity())
        if (n < 0) {
            grow(-n)
            n = DcFastNative.domain_ffi_fast_take(addr, wire.capacity())
        }
        if (n < 1) throw InternalException("domain-ffi fast: bad frame")
        wire.clear()
        wire.get(out.array(), 0, n)
        out.clear()
        out.limit(n)
        when (out.get().toInt()) {
            0 -> return
            1 -> throw (err ?: throw InternalException("domain-ffi fast: undeclared error")).read(skip())
            else -> throw InternalException(readString())
        }
    }

    companion object {
        const val INITIAL = 16 * 1024
        /** The most a frame keeps between calls (#ERR-45). */
        const val KEEP = 256 * 1024
        private val local = object : ThreadLocal<DcFastCall>() {
            override fun initialValue() = DcFastCall()
        }

        private fun address(buf: java.nio.ByteBuffer): Long =
            com.sun.jna.Pointer.nativeValue(com.sun.jna.Native.getDirectBufferPointer(buf))

        @PublishedApi internal fun current(): DcFastCall = local.get()!!

        inline fun <R> call(id: Int, err: FfiConverterRustBuffer<out Exception>?, encode: (DcFastCall) -> Unit, decode: (DcFastCall) -> R): R {
            val c = current()
            try {
                while (true) {
                    c.out.clear()
                    try {
                        encode(c)
                        break
                    } catch (_: java.nio.BufferOverflowException) {
                        c.grow(c.out.capacity() * 2)
                    } catch (_: IndexOutOfBoundsException) {
                        c.grow(c.out.capacity() * 2)
                    }
                }
                c.cross(id, err)
                return decode(c)
            } finally {
                c.shrink()
            }
        }
    }
}

/**
 * UniFFI's string encoding (i32 length + UTF-8) without its per-string
 * CharsetEncoder: ASCII goes straight into the frame's array, anything else
 * through one \\\`encodeToByteArray\\\`. Reads decode in place.
 */
internal object FcString {
    fun allocationSize(value: String): ULong = 4UL + value.length.toULong() * 3UL

    fun write(value: String, buf: java.nio.ByteBuffer) {
        val n = value.length
        val at = buf.position()
        if (buf.hasArray() && buf.remaining() >= 4 + n) {
            val arr = buf.array()
            var p = buf.arrayOffset() + at + 4
            var i = 0
            while (i < n) {
                val c = value[i].code
                if (c >= 0x80) break
                arr[p++] = c.toByte()
                i++
            }
            if (i == n) {
                buf.putInt(n)
                buf.position(at + 4 + n)
                return
            }
        }
        val bytes = value.encodeToByteArray()
        buf.putInt(bytes.size)
        buf.put(bytes)
    }

    fun read(buf: java.nio.ByteBuffer): String {
        val len = buf.getInt()
        val at = buf.position()
        val s = String(buf.array(), buf.arrayOffset() + at, len, Charsets.UTF_8)
        buf.position(at + len)
        return s
    }
}
`

// 3. UniFFI's buffer converters, copied as `Fc…` over [FcString]: UniFFI's
// string writer builds a CharsetEncoder per string (~1 µs each on the
// emulator: a 50-row list paid ~170 µs of it), FcString writes ASCII straight
// into the frame's array. Same bytes on the wire.
const bufferConvs = new Set<string>(["FfiConverterString"])
const blocks: string[] = []
for (const m of src.matchAll(/^public object (FfiConverter\w+)\s*:\s*FfiConverterRustBuffer<[^\n]+?> ?\{\n[^]*?\n\}\n/gm)) {
  bufferConvs.add(m[1])
  blocks.push(m[0])
}
const fc = (text: string) => text.replace(/\bFfiConverter(\w+)\b/g, (all, rest) => (bufferConvs.has(all) ? `Fc${rest}` : all))
const converters = blocks.map((b) => fc(b).replace(/^public object /, "internal object ").replace(/^\s*\/\*\*[^]*?\*\/\n/gm, "")).join("\n")

const kt: string[] = []
const rs: string[] = []
fns.forEach((f, id) => {
  const ffi = externs.get(f.sym)!
  if (ffi.args.length !== f.lowers.length) throw new Error(`${f.name}: ${ffi.args.length} FFI args vs ${f.lowers.length} lowers`)
  // Kotlin
  const enc = f.lowers.map(({ conv, arg }, i) => {
    const t = ffi.args[i]
    if (t !== "RustBuffer.ByValue") return `c.out.${PUT[t]}(${conv}.lower(\`${arg}\`))`
    return conv === "FfiConverterString" ? `c.string(\`${arg}\`)` : `c.buffer(${fc(conv)}, \`${arg}\`)`
  })
  let dec: string
  if (ffi.ret === "Unit") dec = "Unit"
  else if (ffi.ret === "RustBuffer.ByValue") dec = f.lift === "FfiConverterString" ? "c.readString()" : `${fc(f.lift!)}.read(c.skip())`
  else dec = `${f.lift}.lift(c.out.${GET[ffi.ret]}())`
  const throws = f.err ? `@Throws(${f.err}::class) ` : ""
  const errArg = f.err ? fc(errConv(f.err)) : "null"
  kt.push(`    ${throws}fun \`${f.name}\`${f.sig} = DcFastCall.call(${id}, ${errArg}, { c ->${enc.length ? " " + enc.join("; ") : ""} }) { c -> ${dec} }`)
  // Rust
  const params = ffi.args.map((t, i) => `a${i}: ${RS[t]}, `).join("")
  const reads = ffi.args.map((t, i) => `let a${i} = r.${t === "RustBuffer.ByValue" ? "buffer" : RS[t]}()?;`).join(" ")
  const call = `${f.sym}(${ffi.args.map((_, i) => `a${i}, `).join("")}&mut s)`
  const ret = ffi.ret === "Unit" ? "" : ` -> ${RS[ffi.ret]}`
  const finish = ffi.ret === "Unit" ? `{ ${call}; w.unit(s) }` : `{ let v = ${call}; w.${ffi.ret === "RustBuffer.ByValue" ? "buffer" : RS[ffi.ret]}(s, v) }`
  rs.push(`        ${id} => {\n            extern "C" { fn ${f.sym}(${params}s: &mut RustCallStatus)${ret}; }\n            ${reads}${reads ? " " : ""}let mut s = RustCallStatus::default();\n            unsafe { ${finish} }\n        }`)
})

writeFileSync(OUT_KT, `// GENERATED by apps/desktop/crates/domain-ffi/gen-fast.ts from domain_ffi.kt (#EXP-2500). Do not edit.
@file:Suppress("NAME_SHADOWING", "RemoveRedundantBackticks")
package at.exponential.domain.ffi

${[...src.matchAll(/^import [^\n]+$/gm)].map((m) => m[0]).join("\n")}

/**
 * Every top-level domain-ffi export over the fast transport: the same
 * signature and answers as UniFFI's function of the same name, one
 * primitive-only crossing over a direct buffer instead of JNA + RustBuffer
 * structs.
 */
object DcFast {
${kt.join("\n")}
}
${RUNTIME}
${converters}`)
writeFileSync(OUT_RS, `// GENERATED by gen-fast.ts from the Kotlin binding (#EXP-2500). Do not edit.
//! The fast transport's dispatch: export id → UniFFI's own scaffolding symbol.
#![allow(clippy::all, improper_ctypes, unused_unsafe)]
use crate::fast::{Reader, Writer};
use uniffi::{RustBuffer, RustCallStatus};

/// The exports in id order (\`DcFast\`'s ids; tests check them against exports.json).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const EXPORTS: &[&str] = &[
${fns.map((f) => `    "${f.sym.replace("uniffi_domain_ffi_fn_func_", "")}",`).join("\n")}
];

pub(crate) fn dispatch(id: i32, r: &mut Reader, w: &mut Writer) -> Result<(), String> {
    match id {
${rs.join("\n")}
        _ => Err(format!("domain-ffi fast: no export {id}")),
    }
}
`)
console.log(`DcFast: ${fns.length} exports → ${OUT_KT}, ${OUT_RS}`)
