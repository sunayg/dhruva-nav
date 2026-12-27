// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

/** "1.3" and "GB": as Dart `formatBytes` (999.5 MB reads as 1.0 GB, not 1000 MB). */
private fun sizeParts(bytes: Long): Pair<String, String> {
    val gb = 1e9
    val mb = 1e6
    return when {
        bytes >= gb - mb / 2 -> String.format(java.util.Locale.ROOT, "%.1f", bytes / gb) to "GB"
        bytes in 1 until 1_000_000 -> "<1" to "MB"
        else -> Math.round(bytes / mb).toString() to "MB"
    }
}

/**
 * The line under "Importing <set>": "42% · 1.3 of 3.0 GB · about 2 min
 * left". The time is left out while it is [secondsLeft] null; the unit
 * is said once when both sizes use the same one.
 */
internal fun importNotificationText(bytesDone: Long, bytesTotal: Long, secondsLeft: Long?): String {
    val percent = if (bytesTotal <= 0) 0 else (bytesDone.coerceIn(0, bytesTotal) * 100 / bytesTotal).toInt()
    val (totalN, totalU) = sizeParts(bytesTotal.coerceAtLeast(0))
    // Nothing copied yet reads in the total's unit: "0 of 3.0 GB".
    val (doneN, doneU) =
        if (bytesDone <= 0) "0" to totalU else sizeParts(bytesDone)
    val size = if (doneU == totalU) "$doneN of $totalN $totalU" else "$doneN $doneU of $totalN $totalU"
    val parts = arrayListOf("$percent%", size)
    if (secondsLeft != null) {
        parts.add(
            if (secondsLeft < 60) "less than a minute left"
            else "about ${Math.round(secondsLeft / 60.0)} min left",
        )
    }
    return parts.joinToString(" · ")
}

/** "3.0 GB" or "420 MB": one size with its unit. */
internal fun importSizeText(bytes: Long): String {
    val (n, u) = sizeParts(bytes.coerceAtLeast(0))
    return "$n $u"
}

/**
 * The end notification as (title, text), or null for none (a cancelled
 * import). [word] is the job's end word; [summary] is "31,663 files, 3.0 GB";
 * [timedOut] says Android's time limit stopped it.
 */
internal fun importEndNotice(
    word: String,
    setTitle: String,
    summary: String,
    timedOut: Boolean,
): Pair<String, String>? {
    val why = word.substringAfter('\t', "")
    return when (word.substringBefore('\t')) {
        "done" -> "Charts imported: $setTitle" to summary
        "cancelled" -> null
        else -> {
            val reason = why.ifEmpty { if (timedOut) "Android's 6-hour limit" else "" }
            "Import stopped: $setTitle" to
                (if (reason.isNotEmpty()) "$reason. " else "") + "Open Dhruva to resume."
        }
    }
}
