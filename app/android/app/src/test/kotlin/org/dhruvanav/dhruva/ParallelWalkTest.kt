// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Plain JUnit: the folder walk on many threads gives the serial answer. */
class ParallelWalkTest {
    /** 300 folders (a tree 3 wide, ~5 deep), 2,000 files over them. */
    private fun fakeTree(): Map<String, List<Child>> {
        val tree = HashMap<String, MutableList<Child>>()
        tree["root"] = ArrayList()
        val folders = arrayListOf("root")
        var n = 0
        var i = 0
        while (folders.size < 301) {
            val parent = folders[i++]
            for (k in 0 until 3) {
                if (folders.size >= 301) break
                val id = "d${++n}"
                tree[parent]!!.add(Child(id, "dir$k", true, 0, 0))
                tree[id] = ArrayList()
                folders.add(id)
            }
        }
        for (f in 0 until 2000) {
            val parent = folders[f % folders.size]
            tree[parent]!!.add(Child("f$f", "file$f.kap", false, f.toLong(), 1000L + f))
        }
        return tree
    }

    private fun serial(
        tree: Map<String, List<Child>>,
        id: String,
        prefix: String,
        out: MutableList<Found>,
    ) {
        for (c in tree[id]!!) {
            val rel = if (prefix.isEmpty()) c.name else "$prefix/${c.name}"
            if (c.isDir) serial(tree, c.id, rel, out)
            else out.add(Found(rel, c.id, c.size, c.modifiedMs))
        }
    }

    @Test fun sameListAsSerial() {
        val tree = fakeTree()
        val want = ArrayList<Found>().also { serial(tree, "root", "", it) }.sortedBy { it.relPath }
        val got = ParallelWalk(threads = 8) { id, _ -> tree[id]!! }.walk("root")
        assertEquals(2000, got.size)
        assertEquals(want, got)
    }

    @Test fun firstErrorIsRethrown() {
        val tree = fakeTree()
        val calls = AtomicInteger()
        val walk = ParallelWalk(threads = 8) { id, prefix ->
            if (calls.incrementAndGet() == 20) throw IllegalStateException("$prefix: provider broke")
            tree[id]!!
        }
        try {
            walk.walk("root")
            throw AssertionError("should have thrown")
        } catch (e: IllegalStateException) {
            assertTrue(e.message!!.endsWith("provider broke"))
        }
    }

    @Test fun loopIsWalkedOnce() {
        // a contains b, b contains a again (a link loop).
        val tree = mapOf(
            "root" to listOf(Child("a", "a", true, 0, 0), Child("x", "x.kap", false, 5, 6)),
            "a" to listOf(Child("b", "b", true, 0, 0), Child("y", "y.kap", false, 7, 8)),
            "b" to listOf(Child("a", "a", true, 0, 0)),
        )
        val calls = AtomicInteger()
        val got = ParallelWalk(threads = 4) { id, _ -> calls.incrementAndGet(); tree[id]!! }
            .walk("root")
        assertEquals(listOf("a/y.kap", "x.kap"), got.map { it.relPath })
        assertEquals(3, calls.get())
    }
}
