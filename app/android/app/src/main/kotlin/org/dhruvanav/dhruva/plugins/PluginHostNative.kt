// SPDX-License-Identifier: Apache-2.0 OR MIT

package org.dhruvanav.dhruva.plugins

/** JNI entry points of libspike_host.so (the host process only). Spike. */
object PluginHostNative {
    init {
        System.loadLibrary("spike_host")
    }

    /** Blocks until the session ends. mode: 0 host, 1 echo, 2 flood. */
    external fun runHost(fd: Int, mode: Int, workers: Int): Int

    /** Compile and run a tiny module (the :jitprobe process only). force != 0 fails on purpose. 0 = ok. */
    external fun jitProbe(force: Int): Int

    external fun abortSelf()

    /** how 0: openat(dirfd); 1: /proc/self/fd/N path. Returns 0 or errno. */
    external fun dirAccess(dirfd: Int, how: Int): Int
}
