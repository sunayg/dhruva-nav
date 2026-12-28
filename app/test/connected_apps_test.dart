// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Connected apps: the list of let-in AI apps, connecting a new
// one, and the request the person answers. Each case runs in both sizes.

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/connected_apps_page.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/settings_summary.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

const _connect = Key('connectAppButton');
const _allow = Key('allowButton');
const _refuse = Key('refuseButton');
const _routes = Key('requestRoutesSwitch');
const _position = Key('requestPositionSwitch');

/// One run per size and platform in Day, and per size in Dusk and Night.
final _variants = [
  for (final linux in [false, true])
    for (final density in UiDensity.values)
      Variant(density, linux, ColourModeDto.day),
  for (final density in UiDensity.values) ...[
    Variant(density, true, ColourModeDto.dusk),
    Variant(density, true, ColourModeDto.night),
  ],
];

void _each(String name, Future<void> Function(WidgetTester, Variant) body) {
  for (final v in _variants) {
    testWidgets('$name [${v.name}]', (tester) async {
      if (v.linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        await body(tester, v);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }
}

Future<void> _tap(WidgetTester tester, Key key) async {
  await tester.ensureVisible(find.byKey(key));
  await tester.pump();
  await tester.tap(find.byKey(key));
  await tester.pumpAndSettle();
}

ConnectedApp _app(
  String id,
  String name, {
  bool routes = false,
  bool position = false,
  int? lastUsedMs,
}) => ConnectedApp(
  id: id,
  name: name,
  routes: routes,
  position: position,
  lastUsedMs: lastUsedMs,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi()..connectedAppsSupported = true);
  tearDown(() => api.close());

  Future<void> pumpApps(
    WidgetTester tester,
    Variant v, {
    Size view = phone,
  }) async {
    await pumpPage(tester, v, ConnectedAppsPage(api: api), view: view);
    await tester.pumpAndSettle();
  }

  /// Open the gate and have an app ask.
  Future<void> request(WidgetTester tester, {String name = 'My AI app'}) async {
    await _tap(tester, _connect);
    api.emitRequest(name: name);
    await tester.pumpAndSettle();
  }

  test('connectedAppsSummary', () {
    expect(connectedAppsSummary(0), 'None');
    expect(connectedAppsSummary(1), '1 app');
    expect(connectedAppsSummary(2), '2 apps');
  });

  test('lastUsedText', () {
    final now = DateTime(2026, 12, 28, 18);
    int ms(DateTime t) => t.millisecondsSinceEpoch;
    expect(lastUsedText(null, now), 'Not used yet');
    expect(
      lastUsedText(ms(DateTime(2026, 12, 28, 14, 20)), now),
      'Last used today 14:20',
    );
    expect(
      lastUsedText(ms(DateTime(2026, 12, 3, 9, 5)), now),
      'Last used 3 Dec 09:05',
    );
    expect(
      lastUsedText(ms(DateTime(2025, 1, 3, 9, 5)), now),
      'Last used 3 Jan 2025 09:05',
    );
  });

  Future<void> pumpSettings(WidgetTester tester, Variant v) async {
    final watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
    addTearDown(watch.dispose);
    await pumpPage(
      tester,
      v,
      SettingsScreen(
        api: api,
        watch: watch,
        mode: ValueNotifier(v.mode),
        size: ValueNotifier(
          v.density == UiDensity.compact ? UiSize.compact : UiSize.comfortable,
        ),
        onSizeChanged: (_) {},
        mapCentre: () => const LatLng(10.5, 70.25),
        platform: FakeSettingsPlatform(),
      ),
      view: const Size(800, 1200),
    );
    await tester.pumpAndSettle();
  }

  _each('no row on Android', (tester, v) async {
    api.connectedAppsSupported = false;
    await pumpSettings(tester, v);
    expect(find.byKey(const Key('settingsRow_plugins')), findsOneWidget);
    expect(find.byKey(const Key('settingsRow_apps')), findsNothing);
    expect(find.text('Connected apps'), findsNothing);
  });

  _each('the row follows Plugins and counts the apps', (tester, v) async {
    api.apps = [_app('a', 'One'), _app('b', 'Two')];
    await pumpSettings(tester, v);
    final row = find.byKey(const Key('settingsRow_apps'));
    expect(
      find.descendant(of: row, matching: find.text('2 apps')),
      findsOneWidget,
    );
    double top(String id) =>
        tester.getTopLeft(find.byKey(Key('settingsRow_$id'))).dy;
    expect(top('apps'), greaterThan(top('plugins')));
    expect(top('apps'), lessThan(top('about')));
    await tester.tap(row);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('connectedAppsPage')), findsOneWidget);
  });

  _each('connecting shows the line, the time and Copy', (tester, v) async {
    api.apps = [_app('a', 'AI app')];
    api.dhruvadPath = '/home/a b/dhruva/lib/dhruvad';
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String;
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await pumpApps(tester, v);
    expect(find.text('Waiting for the app…'), findsNothing);
    expect(api.gateCalls, isEmpty);
    await _tap(tester, _connect);
    expect(api.gateOpen, isTrue);

    // A name not in the list yet, and the path quoted for its space.
    const line = '"/home/a b/dhruva/lib/dhruvad" mcp --name "AI app 2"';
    expect(find.text(line), findsOneWidget);
    expect(find.text('Waiting for the app…'), findsOneWidget);
    expect(find.text('Open for 10:00'), findsOneWidget);
    await tester.pump(const Duration(seconds: 18));
    expect(find.text('Open for 9:42'), findsOneWidget);
    await _tap(tester, const Key('copyLineButton'));
    expect(copied, line);

    // The name can be changed; quotes can't be typed into the line.
    await tester.enterText(find.byKey(const Key('appNameField')), 'Ch"art\$');
    await tester.pump();
    expect(
      find.text('"/home/a b/dhruva/lib/dhruvad" mcp --name "Chart"'),
      findsOneWidget,
    );
    await tester.enterText(find.byKey(const Key('appNameField')), 'AI app');
    await tester.pump();
    expect(find.textContaining('already in the list'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  _each('the gate closes when its time is up', (tester, v) async {
    await pumpApps(tester, v);
    await _tap(tester, _connect);
    api.emitGate(
      const GateEvent(kind: GateEventKind.closed, id: '', name: '', code: ''),
    );
    await tester.pumpAndSettle();
    expect(find.text('Waiting for the app…'), findsNothing);
    expect(find.byKey(_connect), findsOneWidget);
    expect(
      find.text('Connecting has closed. Tap Connect an AI app again.'),
      findsOneWidget,
    );
  });

  _each('request shows name and code, both switches off', (tester, v) async {
    await pumpApps(tester, v);
    await request(tester);
    expect(find.text('"My AI app" wants to connect.'), findsOneWidget);
    expect(find.text('Code 4827'), findsOneWidget);
    expect(find.text('Charts, tides, weather'), findsOneWidget);
    expect(find.text('Always'), findsOneWidget);
    expect(find.text('Routes and marks'), findsOneWidget);
    expect(find.text('Boat position and tracks'), findsOneWidget);
    expect(
      find.text('It may send what it reads to its own service.'),
      findsOneWidget,
    );
    expect(tester.widget<Switch>(find.byKey(_routes)).value, isFalse);
    expect(tester.widget<Switch>(find.byKey(_position)).value, isFalse);
    expect(
      tester.getSize(find.byKey(_allow)),
      tester.getSize(find.byKey(_refuse)),
    );
    expect(api.apps, isEmpty);
    expect(tester.takeException(), isNull);
  });

  _each('refuse adds nothing', (tester, v) async {
    await pumpApps(tester, v);
    await request(tester);
    await _tap(tester, _refuse);
    expect(api.gateCalls, contains('answer req1 false false false'));
    expect(api.apps, isEmpty);
    expect(find.byKey(_allow), findsNothing);
    expect(find.text('Waiting for the app…'), findsOneWidget);
    expect(api.gateOpen, isTrue);
  });

  _each('allow sends exactly the switches shown', (tester, v) async {
    await pumpApps(tester, v);
    await request(tester);
    await _tap(tester, _position);
    await _tap(tester, _allow);
    expect(api.gateCalls, contains('answer req1 true false true'));
    // One yes, then the gate shuts and the app is listed.
    expect(api.gateOpen, isFalse);
    expect(find.byKey(_allow), findsNothing);
    expect(find.text('My AI app'), findsOneWidget);

    // The switches are off again for the next one.
    await request(tester, name: 'Other');
    expect(tester.widget<Switch>(find.byKey(_position)).value, isFalse);
    await _tap(tester, _routes);
    await _tap(tester, _allow);
    expect(api.gateCalls, contains('answer req1 true true false'));
  });

  _each('the list shows what each may use, and changes it', (tester, v) async {
    api.apps = [
      _app('a', 'My AI app', lastUsedMs: DateTime.now().millisecondsSinceEpoch),
    ];
    await pumpApps(tester, v);
    expect(find.textContaining('Last used today '), findsOneWidget);
    expect(find.text('Position and tracks'), findsOneWidget);
    expect(
      find.text(
        'This keeps honest apps to what you allowed. It can\'t stop a harmful '
        'program on this computer.',
      ),
      findsOneWidget,
    );
    await _tap(tester, const Key('appRoutes_a'));
    expect(api.gateCalls, contains('set a false,false true,false'));
    expect(
      tester.widget<Switch>(find.byKey(const Key('appRoutes_a'))).value,
      isTrue,
    );

    // Changed in another window: say so and show what is there.
    api.setAppError = const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'These choices changed in another window.',
    );
    api.apps = [_app('a', 'My AI app', routes: true, position: true)];
    await _tap(tester, const Key('appRoutes_a'));
    expect(
      find.text('These choices changed in another window.'),
      findsOneWidget,
    );
    expect(
      tester.widget<Switch>(find.byKey(const Key('appPosition_a'))).value,
      isTrue,
    );
  });

  _each('remove asks once', (tester, v) async {
    api.apps = [_app('a', 'My AI app')];
    await pumpApps(tester, v);
    await _tap(tester, const Key('removeApp_a'));
    await _tap(tester, const Key('confirmCancel'));
    expect(api.apps, hasLength(1));
    await _tap(tester, const Key('removeApp_a'));
    await _tap(tester, const Key('confirmOk'));
    expect(api.gateCalls, ['remove a']);
    expect(find.text('My AI app'), findsNothing);
  });

  _each('leaving the page closes the gate', (tester, v) async {
    await pumpPage(
      tester,
      v,
      Builder(
        builder: (context) => TextButton(
          key: const Key('go'),
          onPressed: () => Navigator.of(context).push(
            MaterialPageRoute<void>(
              builder: (_) => ConnectedAppsPage(api: api),
            ),
          ),
          child: const Text('go'),
        ),
      ),
    );
    await _tap(tester, const Key('go'));
    await _tap(tester, _connect);
    // Another window takes over: the gate stays open.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    await tester.pump();
    expect(api.gateOpen, isTrue);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await _tap(tester, const Key('backButton'));
    expect(api.gateOpen, isFalse);

    // Left while it was still opening: shut once it has opened.
    final opened = Completer<void>();
    api.openGateWait = opened.future;
    await _tap(tester, const Key('go'));
    await tester.tap(find.byKey(_connect));
    await tester.pump();
    await _tap(tester, const Key('backButton'));
    opened.complete();
    await tester.pumpAndSettle();
    expect(api.gateOpen, isFalse);
  });

  _each('a request never shows outside this page', (tester, v) async {
    await pumpSettings(tester, v);
    await tester.tap(find.byKey(const Key('settingsRow_apps')));
    await tester.pumpAndSettle();
    await _tap(tester, _connect);
    await _tap(tester, const Key('backButton'));
    api.emitRequest();
    await tester.pumpAndSettle();
    expect(find.textContaining('wants to connect'), findsNothing);
    expect(find.byKey(_allow), findsNothing);
    expect(find.byType(Dialog), findsNothing);
    expect(find.byType(SnackBar), findsNothing);
  });

  _each('damaged list says nobody is let in', (tester, v) async {
    api.appsDamaged = true;
    await pumpApps(tester, v);
    expect(
      find.text("The list of apps can't be read, so nobody is let in."),
      findsOneWidget,
    );
    expect(find.byKey(_connect), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  _each('a long name wraps and hides neither code nor buttons', (
    tester,
    v,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    const name = 'A very long name for an AI app, 40 chars';
    expect(name.length, 40);
    api.apps = [_app('a', name)];
    await pumpApps(tester, v);
    await request(tester, name: name);
    expect(tester.takeException(), isNull);
    for (final part in [
      find.text('"$name" wants to connect.'),
      find.text('Code 4827'),
      find.byKey(_allow),
      find.byKey(_refuse),
    ]) {
      await tester.ensureVisible(part);
      await tester.pump();
      final rect = tester.getRect(part);
      expect(rect.left, greaterThanOrEqualTo(0));
      expect(rect.right, lessThanOrEqualTo(phone.width));
      expect(part.hitTestable(), findsOneWidget);
    }
  });

  _each('no white at night, tap targets hold', (tester, v) async {
    api.apps = [_app('a', 'My AI app')];
    await pumpApps(tester, v, view: const Size(360, 2000));
    expectFloor(tester, v.floor, 'list');
    await expectNoWhite(tester, v);
    await _tap(tester, _connect);
    expectFloor(tester, v.floor, 'waiting');
    await expectNoWhite(tester, v);
    api.emitRequest();
    await tester.pumpAndSettle();
    expectFloor(tester, v.floor, 'request');
    await expectNoWhite(tester, v);
    await _tap(tester, const Key('removeApp_a'));
    await expectNoWhite(tester, v);
    expect(tester.takeException(), isNull);
  });
}
