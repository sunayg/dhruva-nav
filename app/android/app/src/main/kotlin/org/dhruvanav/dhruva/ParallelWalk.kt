// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/** One entry of a folder, as the provider lists it. */
data class Child(
    val id: String,
    val name: String,
    val isDir: Boolean,
    val size: Long,
    val modifiedMs: Long,
)

/** One file found below the root: its path from the root and its provider id. */
data class Found(val relPath: String, val id: String, val size: Long, val modifiedMs: Long)

/**
 * Lists a folder tree on [threads] threads. Listing 1,700 folders one by
 * one is slow because every folder waits for the provider; many at once
 * hide that wait. [children] lists one folder (its id, and its path from
 * the root, for messages); it is called from many threads at once.
 *
 * The first exception from any thread is rethrown by [walk]. A folder id
 * seen twice (a link loop) is walked once. Folders deeper than [maxDepth]
 * are skipped. Pure Kotlin so a plain JUnit test can run it.
 */
class ParallelWalk(
    private val threads: Int = 8,
    private val maxDepth: Int = 32,
    private val children: (folderId: String, prefix: String) -> List<Child>,
) {
    /** Every file below [rootId], sorted by path. */
    fun walk(rootId: String): List<Found> {
        val seen = ConcurrentHashMap.newKeySet<String>()
        val out = ConcurrentLinkedQueue<Found>()
        val error = AtomicReference<Throwable?>(null)
        val outstanding = AtomicInteger(0)
        val done = CountDownLatch(1)
        val pool = Executors.newFixedThreadPool(threads) { r ->
            Thread(r, "chart-walk").also { it.isDaemon = true }
        }

        fun submit(id: String, prefix: String, depth: Int) {
            if (depth > maxDepth || !seen.add(id)) return
            outstanding.incrementAndGet()
            pool.execute {
                try {
                    // After a failure the rest is skipped, not listed.
                    if (error.get() == null) {
                        for (c in children(id, prefix)) {
                            val rel = if (prefix.isEmpty()) c.name else "$prefix/${c.name}"
                            if (c.isDir) submit(c.id, rel, depth + 1)
                            else out.add(Found(rel, c.id, c.size, c.modifiedMs))
                        }
                    }
                } catch (t: Throwable) {
                    error.compareAndSet(null, t)
                } finally {
                    if (outstanding.decrementAndGet() == 0) done.countDown()
                }
            }
        }

        try {
            submit(rootId, "", 0)
            if (outstanding.get() > 0) done.await()
        } finally {
            pool.shutdown()
        }
        error.get()?.let { throw it }
        return out.sortedBy { it.relPath }
    }
}
