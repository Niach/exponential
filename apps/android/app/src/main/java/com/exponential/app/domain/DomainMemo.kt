package com.exponential.app.domain

/**
 * #EXP-2493: the last answers of one domain-core export, keyed by its input
 * (value equality). A recomposition that hands a wrapper the same rows again
 * reads the answer back instead of crossing JNA (a crossing costs tens of
 * microseconds; the rule behind it is pure, so an equal input = the same
 * answer). Bounded: the least recently used entry goes past [capacity].
 */
internal class DomainMemo<K : Any, V>(private val capacity: Int = 32) {
    private val entries = object : LinkedHashMap<K, Any?>(capacity, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<K, Any?>?): Boolean = size > capacity
    }

    @Suppress("UNCHECKED_CAST")
    @Synchronized
    fun get(key: K, compute: (K) -> V): V {
        if (entries.containsKey(key)) return entries[key] as V
        return compute(key).also { entries[key] = it }
    }
}
