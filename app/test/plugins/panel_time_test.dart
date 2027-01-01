// SPDX-License-Identifier: GPL-3.0-or-later

// A pick's time is asked for when its layer and panel have been drawn
// again, and at each redraw after, until there is an answer or 3 s are up.

import 'dart:async';

import 'package:dhruva/plugins/panel_time.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late PanelTime time;
  late int asked;
  late bool answer;
  late bool Function() wanted;

  /// Set to hold a question until it is completed.
  Completer<bool>? held;

  Future<void> pass(WidgetTester tester, int ms) =>
      tester.pump(Duration(milliseconds: ms));

  void arm() {
    time = PanelTime();
    asked = 0;
    answer = false;
    held = null;
    time.wait('p', 'main', (w) async {
      asked++;
      wanted = w;
      return held?.future ?? Future.value(answer);
    });
  }

  for (final layerFirst in [true, false]) {
    testWidgets('asks at once after both, layer first: $layerFirst', (
      tester,
    ) async {
      arm();
      layerFirst ? time.layerWritten('p') : time.panelChanged('p', 'main');
      expect(asked, 0);
      answer = true;
      layerFirst ? time.panelChanged('p', 'main') : time.layerWritten('p');
      expect(asked, 1);
      await pass(tester, 0);
      // Answered: nothing more, and no timer is left for the test to trip on.
      time.layerWritten('p');
      time.panelChanged('p', 'main');
      expect(asked, 1);
    });
  }

  testWidgets('no answer yet: asks again at the next redraw', (tester) async {
    arm();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    await pass(tester, 1000);
    expect(asked, 1);
    answer = true;
    time.layerWritten('p');
    await pass(tester, 0);
    expect(asked, 2);
    time.layerWritten('p');
    expect(asked, 2);
  });

  testWidgets('one question at a time: a redraw during one asks after it', (
    tester,
  ) async {
    arm();
    final first = held = Completer<bool>();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    expect(asked, 1);
    held = null;
    answer = true;
    first.complete(false);
    await pass(tester, 0);
    expect(asked, 2);
  });

  testWidgets('a redraw during a question that is answered asks no more', (
    tester,
  ) async {
    arm();
    final first = held = Completer<bool>();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    time.layerWritten('p');
    first.complete(true);
    await pass(tester, 0);
    expect(asked, 1);
  });

  testWidgets('given up at 3 s, also a question on its way', (tester) async {
    arm();
    final first = held = Completer<bool>();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    time.layerWritten('p');
    await pass(tester, 2900);
    expect(wanted(), isTrue);
    await pass(tester, 200);
    expect(wanted(), isFalse);
    first.complete(false);
    await pass(tester, 0);
    time.layerWritten('p');
    expect(asked, 1);
  });

  testWidgets('another plugin or panel is not it', (tester) async {
    arm();
    time.layerWritten('q');
    time.panelChanged('p', 'other');
    time.panelChanged('q', 'main');
    time.layerWritten('p');
    await pass(tester, 4000);
    time.panelChanged('p', 'main');
    expect(asked, 0);
  });

  testWidgets('called off, also a question on its way', (tester) async {
    arm();
    time.cancel();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    expect(asked, 0);
    arm();
    final first = held = Completer<bool>();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    time.layerWritten('p');
    expect(wanted(), isTrue);
    time.cancel();
    expect(wanted(), isFalse);
    first.complete(false);
    await pass(tester, 0);
    expect(asked, 1);
  });

  testWidgets('tried again when asked to, once both came', (tester) async {
    arm();
    time.layerWritten('p');
    time.retry();
    expect(asked, 0);
    time.panelChanged('p', 'main');
    await pass(tester, 0);
    answer = true;
    time.retry();
    await pass(tester, 0);
    expect(asked, 2);
  });
}
