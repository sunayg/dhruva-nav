// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

// Android reads charts only from Dhruva's own Charts folder, so no build
// asks for storage access (issue #81).
void main() {
  test('the manifest asks for no storage access', () {
    final text = File('android/app/src/main/AndroidManifest.xml')
        .readAsStringSync();
    for (final name in [
      'MANAGE_EXTERNAL_STORAGE',
      'READ_EXTERNAL_STORAGE',
      'requestLegacyExternalStorage',
    ]) {
      expect(text, isNot(contains(name)), reason: name);
    }
  });
}
