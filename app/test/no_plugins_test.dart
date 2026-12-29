// SPDX-License-Identifier: GPL-3.0-or-later

// With no plugin installed the app is whole, and nothing of a plugin shows:
// no row, button, switch or time bar.

import 'package:dhruva/app.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart';

/// The keys only a plugin can put on a screen.
const _ofPlugins = [
  'menuExtra_',
  'chartButton',
  'pluginShown',
  'timeBar',
  'fieldsHere_',
  'pluginPanel',
];

void expectNoPlugin(String where) {
  final found = find.byWidgetPredicate((w) {
    final key = w.key;
    return key is ValueKey<String> && _ofPlugins.any(key.value.startsWith);
  });
  expect(found, findsNothing, reason: where);
}

void main() {
  eachVariant('with no plugin, nothing of one shows', (tester, v) async {
    tester.view.physicalSize = const Size(500, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = FakeEngineApi();
    addTearDown(api.close);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialMode: v.mode,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );

    Future<void> settle() async {
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    Future<void> openFromMenu(String key) async {
      await tester.tap(find.byKey(const Key('menuButton')));
      await settle();
      expectNoPlugin('Menu');
      final row = find.byKey(Key(key));
      await tester.ensureVisible(row);
      await settle();
      await tester.tap(row);
      await settle();
    }

    await settle();
    expect(find.byType(FlutterMap), findsOneWidget);
    expectNoPlugin('the chart');

    await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
    await settle();
    expectNoPlugin('a tap on the chart');
    await tester.binding.handlePopRoute();
    await settle();

    await tester.tap(find.byKey(const Key('groupButton')));
    await settle();
    expect(find.byKey(const Key('groupSheet')), findsOneWidget);
    expectNoPlugin('the Charts sheet');
    await tester.binding.handlePopRoute();
    await settle();

    await openFromMenu('menuPlace_settings');
    expectNoPlugin('Settings');
    expect(tester.takeException(), isNull);
  });
}
