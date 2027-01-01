// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

/** Which metered flags [NetworkInfo] reports. No Android types. */
class MeteredFlag {
    private var last: Boolean? = null

    /** Start again from [now]; null when there is no network. */
    fun reset(now: Boolean?) {
        last = now
    }

    /** The network is gone: the next one is reported, whatever its flag. */
    fun lost() {
        last = null
    }

    /** True when [metered] is news, to be reported. */
    fun changed(metered: Boolean): Boolean {
        if (last == metered) return false
        last = metered
        return true
    }

    companion object {
        /** The flag of the network in use; null when there is none. */
        fun of(hasNetwork: Boolean, metered: Boolean): Boolean? =
            if (hasNetwork) metered else null
    }
}
