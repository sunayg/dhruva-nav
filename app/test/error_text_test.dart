// SPDX-License-Identifier: GPL-3.0-or-later

// An engine error with no words of its own is said in plain words; the kind
// goes to the log only.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const silent = BridgeError(kind: BridgeErrorKind.store, message: '');
  const spoke = BridgeError(
    kind: BridgeErrorKind.store,
    message: 'The disk is full',
  );

  late List<String?> log;
  late DebugPrintCallback old;

  setUp(() {
    log = [];
    old = debugPrint;
    debugPrint = (m, {wrapWidth}) => log.add(m);
  });
  tearDown(() => debugPrint = old);

  test('no words: a plain sentence, and the kind in the log', () {
    expect(errorText(silent), 'Something went wrong. Try again.');
    expect(log.single, contains('store'));
  });

  test('the engine\'s own words are kept', () {
    expect(errorText(spoke), 'The disk is full');
    expect(
      failedText('Could not read the marks', spoke),
      'Could not read the marks: The disk is full',
    );
    expect(log, isEmpty);
  });

  test('after what failed it is still one sentence', () {
    expect(
      failedText('Could not read the marks', silent),
      'Could not read the marks. Try again.',
    );
    expect(log.single, contains('store'));
  });

  test('a refused save with no words', () {
    expect(notSavedText(errorText(silent)), 'Not saved. Try again.');
    expect(notSavedText('Too long'), 'Not saved: Too long');
  });
}
