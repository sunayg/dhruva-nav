// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

/**
 * The Rust import job (`app/rust/src/android_import.rs`), called through
 * JNI. Dart's engine loads the same library, and both see one job registry
 * in this process. All logic is in Rust; Kotlin only opens files.
 */
object ImportNative {
    init {
        System.loadLibrary("dhruva_bridge")
    }

    /** `"<index>\t<docUri>"` of the next file to copy, or null when none is left. */
    @JvmStatic external fun next(id: String): String?

    /**
     * Copy file [index] from [fd]. Null when it worked, else the error text.
     * Rust owns the descriptor from this call on, on every path.
     */
    @JvmStatic external fun copy(id: String, index: Int, fd: Int): String?

    /** File [index] could not be opened: the job stops with [message]. */
    @JvmStatic external fun fail(id: String, index: Int, message: String)

    /**
     * End the job: `"done"`, `"cancelled"`, `"stopped"` or `"stopped\t<why>"`.
     * Call once, after every worker returned. Can take seconds (the commit).
     */
    @JvmStatic external fun finish(id: String): String

    /** Ask the job to stop, keeping what is copied. */
    @JvmStatic external fun stop(id: String)

    /** `[bytesDone, bytesTotal, filesDone, filesTotal]`, or null for no such job. */
    @JvmStatic external fun progress(id: String): LongArray?
}
