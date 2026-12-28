// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Connected apps: a switch for each plugin an AI app may use.
// Each case runs in both sizes, with the Linux and Android density rules.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/connected_apps_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _needPosition = 'Turn on Position first. It can read it.';
const _needRoutes = 'Turn on Routes and marks first. It can read them.';
const _tells =
    'This app could tell it where the boat is, and it can use the internet.';

const _routing = Key('appPlugin_a_routing');
const _weather = Key('appPlugin_a_weather');

AppPlugin _plugin(
  String id,
  String name, {
  bool on = false,
  List<String> needs = const [],
  bool network = false,
}) => AppPlugin(id: id, name: name, on_: on, needs: needs, network: network);

ConnectedApp _app(
  List<AppPlugin> plugins, {
  bool routes = false,
  bool position = false,
  String name = 'My AI app',
}) => ConnectedApp(
  id: 'a',
  name: name,
  routes: routes,
  position: position,
  overVpn: false,
  plugins: plugins,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi()..connectedAppsSupported = true);
  tearDown(() => api.close());

  Future<void> pumpApps(WidgetTester tester, Variant v) async {
    await pumpPage(tester, v, ConnectedAppsPage(api: api));
    await tester.pumpAndSettle();
  }

  Future<void> tap(WidgetTester tester, Key key) async {
    await tester.ensureVisible(find.byKey(key));
    await tester.pump();
    await tester.tap(find.byKey(key));
    await tester.pumpAndSettle();
  }

  Switch sw(WidgetTester tester, Key key) =>
      tester.widget<Switch>(find.byKey(key));

  eachVariant('plugins start off and only those with tools show', (
    tester,
    v,
  ) async {
    api.apps = [
      _app([_plugin('weather', 'Weather'), _plugin('routing', 'Routing')]),
    ];
    await pumpApps(tester, v);
    expect(sw(tester, _weather).value, isFalse);
    expect(sw(tester, _routing).value, isFalse);
    // Under the app's own switches, above Remove.
    double top(Key k) => tester.getTopLeft(find.byKey(k)).dy;
    expect(top(_weather), greaterThan(top(const Key('appPosition_a'))));
    expect(top(_routing), lessThan(top(const Key('removeApp_a'))));
    await tap(tester, _weather);
    expect(api.gateCalls, contains('plugin a weather true'));
    expect(sw(tester, _weather).value, isTrue);
    expect(sw(tester, _routing).value, isFalse);

    // A new request shows none.
    api.apps = [];
    await tap(tester, const Key('connectAppButton'));
    api.emitRequest(name: 'Other');
    await tester.pumpAndSettle();
    final asked = find.byKey(const Key('appRequest'));
    expect(
      find.descendant(of: asked, matching: find.byType(Switch)),
      findsNWidgets(2),
    );
  });

  eachVariant('a plugin that needs Position is grey and says why', (
    tester,
    v,
  ) async {
    api.apps = [
      _app([
        _plugin('weather', 'Weather', needs: ['Routes and marks']),
        _plugin('routing', 'Routing', needs: ['Position', 'Routes and marks']),
      ], routes: true),
    ];
    await pumpApps(tester, v);
    expect(sw(tester, _routing).onChanged, isNull);
    expect(sw(tester, _weather).onChanged, isNotNull);
    expect(find.text(_needPosition), findsOneWidget);
    expect(find.textContaining(_needRoutes), findsNothing);
    Color? colour(String name) =>
        tester.widget<Text>(find.text(name)).style!.color;
    expect(colour('Routing')!.a, lessThan(colour('Weather')!.a));

    await tap(tester, const Key('appPosition_a'));
    expect(find.text(_needPosition), findsNothing);
    expect(sw(tester, _routing).onChanged, isNotNull);
    await tap(tester, _routing);
    expect(sw(tester, _routing).value, isTrue);

    // Off again: it greys, and can still be switched off.
    await tap(tester, const Key('appRoutes_a'));
    expect(find.textContaining(_needRoutes), findsNWidgets(2));
    expect(sw(tester, _weather).onChanged, isNull);
    await tap(tester, _routing);
    expect(api.gateCalls, contains('plugin a routing false'));
    expect(sw(tester, _routing).onChanged, isNull);
  });

  eachVariant('the switch says when the app could give the boat away', (
    tester,
    v,
  ) async {
    api.apps = [
      _app([
        _plugin('weather', 'Weather', network: true),
        _plugin('routing', 'Routing'),
      ]),
    ];
    await pumpApps(tester, v);
    expect(find.text(_tells), findsNothing);
    await tap(tester, const Key('appPosition_a'));
    // Only the plugin that may use the internet, before it is switched on.
    expect(find.text(_tells), findsOneWidget);
    expect(sw(tester, _weather).value, isFalse);
    final line = tester.renderObject<RenderParagraph>(
      find.descendant(of: find.text(_tells), matching: find.byType(RichText)),
    );
    expect(line.maxLines, isNull);
    expect(
      tester.getTopLeft(find.text(_tells)).dy,
      lessThan(tester.getTopLeft(find.text('Routing')).dy),
    );
  });

  eachVariant('a plugin without the interface has no row', (tester, v) async {
    await installInto(api, offerOf());
    api.apps = [
      _app([_plugin('weather', 'Weather')]),
    ];
    await pumpApps(tester, v);
    expect(find.text('Weather'), findsOneWidget);
    expect(find.text('Range rings'), findsNothing);
    expect(find.byType(Switch), findsNWidgets(4)); // VPN, Routes, Position, it
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in ColourModeDto.values) {
        final v = Variant(density, linux, mode);
        testWidgets('long names wrap, no white at night, tap targets hold '
            '[${v.name}]', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          try {
            const long = 'Weather routing with a very long plugin name indeed';
            api.apps = [
              _app(
                [
                  _plugin(
                    'routing',
                    long,
                    needs: ['Position', 'Routes and marks'],
                    network: true,
                  ),
                  _plugin('weather', long, network: true),
                ],
                position: true,
                name: 'Passage planner with a very long name ab',
              ),
            ];
            await pumpApps(tester, v);
            await tester.ensureVisible(find.byKey(const Key('removeApp_a')));
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
            for (final f in [find.text(long), find.textContaining(_tells)]) {
              for (var i = 0; i < f.evaluate().length; i++) {
                final p = tester.renderObject<RenderParagraph>(
                  find.descendant(of: f.at(i), matching: find.byType(RichText)),
                );
                expect(p.didExceedMaxLines, isFalse);
                expect(p.maxLines, isNull);
              }
              expect(f, findsNWidgets(2));
            }
            expectFloor(tester, v.floor, 'apps ${v.name}');
            await expectNoWhite(tester, v);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }
}
