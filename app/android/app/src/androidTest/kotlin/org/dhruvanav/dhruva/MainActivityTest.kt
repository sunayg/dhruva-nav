// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import androidx.test.rule.ActivityTestRule
import dev.flutter.plugins.integration_test.FlutterTestRunner
import org.junit.Rule
import org.junit.runner.RunWith

// Runs the Dart integration tests (app/integration_test/) as an Android
// instrumentation test, for Firebase Test Lab.
@RunWith(FlutterTestRunner::class)
class MainActivityTest {
    @Rule
    @JvmField
    val rule: ActivityTestRule<MainActivity> =
        ActivityTestRule(MainActivity::class.java, true, false)
}
