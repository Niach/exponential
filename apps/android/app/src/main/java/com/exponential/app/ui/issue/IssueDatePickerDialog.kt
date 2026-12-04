package com.exponential.app.ui.issue

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

// ISO `yyyy-MM-dd` ⇄ UTC-midnight millis, shared with the glass DueDateSheet
// (EXP-240) — the M3 DatePickerState speaks epoch millis in UTC.
internal fun isoDateToUtcMillis(value: String?): Long? = value?.let {
    runCatching {
        DateTimeFormatter.ISO_LOCAL_DATE.parse(it)
        Instant.parse(it + "T00:00:00Z").toEpochMilli()
    }.getOrNull()
}

internal fun utcMillisToIsoDate(millis: Long): String =
    Instant.ofEpochMilli(millis).atZone(ZoneId.of("UTC")).toLocalDate().toString()
