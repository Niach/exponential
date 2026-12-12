package com.exponential.app.domain

import java.lang.reflect.Array as ReflectArray
import java.lang.reflect.Field
import java.lang.reflect.Modifier
import java.util.IdentityHashMap

/**
 * #EXP-2689: the bytes held by [root] and by nothing in [shared]: the
 * objects reachable from [root] that are not reachable from [shared], each
 * counted once at its shallow size on a 64-bit JVM with compressed oops
 * (12 B header, 4 B references, 8 B alignment). A walk of the objects
 * themselves, not a heap delta: a whole-heap `totalMemory - freeMemory`
 * across a GC also counted whatever the test executor's other threads
 * allocated meanwhile, and failed CI under load. Deterministic, so the
 * budgets can stay tight.
 *
 * JDK classes (their fields closed to reflection) are sized
 * by what they hold: a String by its characters (Latin-1 = 1 B, else 2 B),
 * a box by its value, a collection by its slots and its elements. Enums and
 * `Class`es are shared by everything, never counted.
 */
internal fun retainedSize(root: Any, vararg shared: Any): Long {
    val seen = IdentityHashMap<Any, Unit>()
    shared.forEach { walk(it, seen) {} }
    var total = 0L
    walk(root, seen) { total += it }
    return total
}

private fun align(bytes: Long): Long = (bytes + 7) and 7L.inv()

private const val HEADER = 12L
private const val REF = 4L
private const val ARRAY_HEADER = 16L

private fun primitiveSize(type: Class<*>): Long = when (type) {
    java.lang.Long.TYPE, java.lang.Double.TYPE -> 8
    java.lang.Integer.TYPE, java.lang.Float.TYPE -> 4
    java.lang.Short.TYPE, java.lang.Character.TYPE -> 2
    else -> 1
}

/** A JDK class: its fields are closed to reflection. */
private fun isJdk(cls: Class<*>): Boolean =
    cls.classLoader == null || cls.name.startsWith("java.") || cls.name.startsWith("javax.") ||
        cls.name.startsWith("jdk.") || cls.name.startsWith("sun.")

private val fieldsByClass = HashMap<Class<*>, List<Field>>()

/** [cls]'s instance fields across its hierarchy, stopping at the JDK's. */
private fun instanceFields(cls: Class<*>): List<Field> = fieldsByClass.getOrPut(cls) {
    generateSequence(cls) { it.superclass }
        .takeWhile { !isJdk(it) }
        .flatMap { it.declaredFields.asSequence() }
        .filter { !Modifier.isStatic(it.modifiers) }
        .onEach { it.isAccessible = true }
        .toList()
}

private fun walk(start: Any, seen: IdentityHashMap<Any, Unit>, count: (Long) -> Unit) {
    val stack = ArrayDeque<Any>()
    fun visit(o: Any?) {
        if (o == null || o is Enum<*> || o is Class<*> || seen.containsKey(o)) return
        seen[o] = Unit
        stack.addLast(o)
    }
    visit(start)
    while (stack.isNotEmpty()) {
        val o = stack.removeLast()
        val cls = o.javaClass
        when {
            o is String -> {
                val wide = o.any { it.code > 0xFF }
                // The String (hash, coder, value) and its byte[].
                count(align(HEADER + 4 + 1 + 1 + REF) + align(ARRAY_HEADER + o.length.toLong() * if (wide) 2 else 1))
            }
            cls.isArray -> {
                val n = ReflectArray.getLength(o).toLong()
                val component = cls.componentType
                if (component.isPrimitive) {
                    count(align(ARRAY_HEADER + n * primitiveSize(component)))
                } else {
                    count(align(ARRAY_HEADER + n * REF))
                    @Suppress("UNCHECKED_CAST")
                    (o as kotlin.Array<Any?>).forEach(::visit)
                }
            }
            !isJdk(cls) -> {
                val fields = instanceFields(cls)
                count(align(HEADER + fields.sumOf { if (it.type.isPrimitive) primitiveSize(it.type) else REF }))
                fields.forEach { if (!it.type.isPrimitive) visit(it.get(o)) }
            }
            o is Number || o is Boolean || o is Char -> count(16)
            o is Map<*, *> -> {
                // A hash map: the object, its table and one node per entry.
                count(48 + align(ARRAY_HEADER + o.size.toLong().coerceAtLeast(16) * REF) + o.size * 32L)
                o.forEach { (k, v) -> visit(k); visit(v) }
            }
            o is Collection<*> -> {
                // An array list: the object and its slots.
                count(24 + align(ARRAY_HEADER + o.size * REF))
                o.forEach(::visit)
            }
            else -> count(HEADER + 4)
        }
    }
}
