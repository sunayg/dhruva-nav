// SPDX-License-Identifier: GPL-3.0-or-later

// A pick's time is asked once, when its layer and panel have been drawn
// again; else not at all.

import 'package:dhruva/plugins/panel_time.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late PanelTime time;
  late int asked;
  late bool Function() wanted;

  Future<void> pass(WidgetTester tester, int ms) =>
      tester.pump(Duration(milliseconds: ms));

  void arm() {
    time = PanelTime();
    asked = 0;
    time.wait('p', 'main', (w) {
      asked++;
      wanted = w;
    });
  }

  for (final layerFirst in [true, false]) {
    testWidgets('asks once after both, layer first: $layerFirst', (
      tester,
    ) async {
      arm();
      layerFirst ? time.layerWritten('p') : time.panelChanged('p', 'main');
      await pass(tester, 1500);
      expect(asked, 0);
      layerFirst ? time.panelChanged('p', 'main') : time.layerWritten('p');
      await pass(tester, 1200);
      expect(asked, 1);
      expect(wanted(), isTrue);
      time.layerWritten('p');
      await pass(tester, 5000);
      expect(asked, 1);
    });
  }

  testWidgets('a write held back is waited for', (tester) async {
    arm();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    await pass(tester, 900);
    time.layerWritten('p');
    await pass(tester, 900);
    expect(asked, 0);
    await pass(tester, 300);
    expect(asked, 1);
  });

  testWidgets('writes that never stop are asked about at 3 s', (tester) async {
    arm();
    time.panelChanged('p', 'main');
    for (var i = 0; i < 5; i++) {
      time.layerWritten('p');
      await pass(tester, 500);
    }
    expect(asked, 0);
    time.layerWritten('p');
    await pass(tester, 500);
    expect(asked, 1);
  });

  testWidgets('another plugin or panel is not it: given up', (tester) async {
    arm();
    time.layerWritten('q');
    time.panelChanged('p', 'other');
    time.panelChanged('q', 'main');
    time.layerWritten('p');
    await pass(tester, 4000);
    time.panelChanged('p', 'main');
    await pass(tester, 2000);
    expect(asked, 0);
  });

  testWidgets('called off, also a question on its way', (tester) async {
    arm();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    time.cancel();
    await pass(tester, 5000);
    expect(asked, 0);
    arm();
    time.layerWritten('p');
    time.panelChanged('p', 'main');
    await pass(tester, 1200);
    expect(wanted(), isTrue);
    time.cancel();
    expect(wanted(), isFalse);
  });
}
