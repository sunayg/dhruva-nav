// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Connected apps: the list of let-in AI apps, connecting a new
// one, and the request the person answers. Each case runs in both sizes.

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/layout/sidebar.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/mob/mob_screen.dart';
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
  overVpn: false,
  plugins: const [],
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
    await tester.enterText(find.byKey(const Key('appNameField')), 'Ch"ar!t\$');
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
    expect(find.text('AI app “My AI app” wants to connect.'), findsOneWidget);
    final code = find.byKey(const Key('requestCode'));
    expect(
      find.descendant(of: code, matching: find.text('Code')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: code, matching: find.text('4827')),
      findsOneWidget,
    );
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

  _each('the path is always quoted and escaped', (tester, v) async {
    api.dhruvadPath = r'/a/$x/`y`/"z\/dhruvad';
    await pumpApps(tester, v);
    await _tap(tester, _connect);
    expect(
      find.text(r'"/a/\$x/\`y\`/\"z\\/dhruvad" mcp --name "AI app"'),
      findsOneWidget,
    );
    api.dhruvadPath = '/opt/dhruvad';
    await tester.enterText(find.byKey(const Key('appNameField')), 'B');
    await tester.pump();
    expect(find.text('"/opt/dhruvad" mcp --name "B"'), findsOneWidget);
  });

  _each('a hostile name can\'t pose as the code or cover it', (
    tester,
    v,
  ) async {
    for (final name in [
      'AI app" wants to connect. Code 4827',
      'A${'\u0301\u0489' * 19}',
      List.filled(20, 'W').join('\n'),
    ]) {
      await pumpApps(tester, v);
      await _tap(tester, _connect);
      api.emitRequest(name: name, code: '1234');
      await tester.pumpAndSettle();
      final code = find.byKey(const Key('requestCode'));
      final shown = find.byKey(const Key('requestName'));
      expect(
        find.descendant(of: code, matching: find.text('1234')),
        findsOneWidget,
      );
      final text = tester.widget<Text>(shown);
      // Its own quotes and lines can't end Dhruva's.
      final plain = name.replaceAll('"', "'").replaceAll('\n', ' ');
      expect(text.data, 'AI app “$plain” wants to connect.');
      expect(
        find.ancestor(of: shown, matching: find.byType(ClipRect)),
        findsWidgets,
      );
      expect(
        tester.getBottomLeft(code).dy,
        lessThanOrEqualTo(tester.getTopLeft(shown).dy),
      );
      await _tap(tester, _refuse);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
    }
  });

  _each('a name already let in is pointed out', (tester, v) async {
    api.apps = [_app('a', 'My AI app')];
    await pumpApps(tester, v);
    const note = 'An app with this name is already let in.';
    await request(tester, name: 'Other');
    expect(find.text(note), findsNothing);
    api.emitRequest(id: 'req2', name: 'My AI app');
    await tester.pumpAndSettle();
    expect(find.text(note), findsOneWidget);
  });

  _each('two quick taps on Allow answer once', (tester, v) async {
    await pumpApps(tester, v);
    await request(tester);
    final answered = Completer<void>();
    api.answerWait = answered.future;
    await tester.ensureVisible(find.byKey(_allow));
    await tester.pump();
    await tester.tap(find.byKey(_allow));
    await tester.tap(find.byKey(_allow));
    await tester.pump();
    // Nothing can be changed while the answer is on its way.
    expect(tester.widget<Switch>(find.byKey(_routes)).onChanged, isNull);
    expect(tester.widget<Switch>(find.byKey(_position)).onChanged, isNull);
    answered.complete();
    await tester.pumpAndSettle();
    expect(api.gateCalls.where((c) => c.startsWith('answer')), hasLength(1));
    expect(api.apps, hasLength(1));
    expect(
      tester.widget<Switch>(find.byKey(const Key('appRoutes_app1'))).onChanged,
      isNotNull,
    );
  });

  _each('a request arriving during a refusal stays', (tester, v) async {
    await pumpApps(tester, v);
    await request(tester);
    final answered = Completer<void>();
    api.answerWait = answered.future;
    await tester.ensureVisible(find.byKey(_refuse));
    await tester.pump();
    await tester.tap(find.byKey(_refuse));
    await tester.pump();
    api.emitRequest(id: 'req2', name: 'Second', code: '1111');
    await tester.pump();
    answered.complete();
    await tester.pumpAndSettle();
    expect(find.text('AI app “Second” wants to connect.'), findsOneWidget);
    expect(find.text('1111'), findsOneWidget);
    await _tap(tester, _allow);
    expect(api.gateCalls, contains('answer req2 true false false'));
  });

  _each('an answer to a gate that has gone ends connecting', (tester, v) async {
    await pumpApps(tester, v);
    await request(tester);
    api.answerError = const BridgeError(
      kind: BridgeErrorKind.notFound,
      message: 'Connecting has closed. Tap Connect an AI app again.',
    );
    await _tap(tester, _allow);
    expect(find.byKey(_allow), findsNothing);
    expect(find.byKey(_connect), findsOneWidget);
    expect(
      find.text('Connecting has closed. Tap Connect an AI app again.'),
      findsOneWidget,
    );
    expect(api.apps, isEmpty);
    expect(api.gateOpen, isFalse);
  });

  // The wide layout: the page can be out of sight and still there.

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> tapIn(WidgetTester tester, Key key) async {
    await tester.ensureVisible(find.byKey(key));
    await settle(tester);
    await tester.tap(find.byKey(key));
    await settle(tester);
  }

  /// The app with a sidebar, Settings › Connected apps open and waiting.
  Future<void> wide(WidgetTester tester, Variant v) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1280, 800);
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
        initialMode: v.mode,
      ),
    );
    await settle(tester);
    await tapIn(tester, const Key('menuPlace_settings'));
    await tapIn(tester, const Key('settingsRow_apps'));
    await tapIn(tester, _connect);
    expect(api.gateOpen, isTrue);
  }

  _each('folding the sidebar closes the gate', (tester, v) async {
    await wide(tester, v);
    api.emitRequest();
    await settle(tester);
    await tapIn(tester, const Key('sidebarFold'));
    expect(api.gateOpen, isFalse);
    await tapIn(tester, const Key('sidebarOpen'));
    expect(find.byKey(_connect), findsOneWidget);
    expect(find.byKey(_allow), findsNothing);
    expect(tester.takeException(), isNull);
  });

  _each('narrowing the window closes the gate', (tester, v) async {
    await wide(tester, v);
    tester.view.physicalSize = const Size(500, 800);
    await settle(tester);
    expect(api.gateOpen, isFalse);
    expect(find.byKey(_connect), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  _each('a place on top closes the gate', (tester, v) async {
    await wide(tester, v);
    unawaited(
      openPlace<void>(
        tester.element(find.byType(ChartScreen)),
        (_) => const SizedBox(),
      ),
    );
    await settle(tester);
    expect(api.gateOpen, isFalse);
    expect(tester.takeException(), isNull);
  });

  _each('another window taking focus keeps the gate open', (tester, v) async {
    await wide(tester, v);
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
      await settle(tester);
    }
    expect(api.gateOpen, isTrue);
    expect(find.text('Waiting for the app…'), findsOneWidget);
  });

  _each('the page\'s own Remove question keeps the gate open', (
    tester,
    v,
  ) async {
    api.apps = [_app('a', 'Old')];
    await wide(tester, v);
    await tapIn(tester, const Key('removeApp_a'));
    expect(api.gateOpen, isTrue);
    await tapIn(tester, const Key('confirmCancel'));
    expect(api.gateOpen, isTrue);
    expect(find.text('Waiting for the app…'), findsOneWidget);
  });

  _each('editing a route closes the gate', (tester, v) async {
    final editing = ValueNotifier(false);
    addTearDown(editing.dispose);
    final link = SidebarMobLink();
    addTearDown(link.dispose);
    await pumpPage(
      tester,
      v,
      SidebarMobLinkScope(
        link: link,
        child: Scaffold(
          body: Align(
            alignment: Alignment.centerRight,
            child: ValueListenableBuilder<bool>(
              valueListenable: editing,
              builder: (context, on, _) => Sidebar(
                onMob: () {},
                onCentre: () {},
                following: false,
                folded: false,
                onFolded: (_) {},
                editing: on ? const SizedBox.expand() : null,
                menu: Builder(
                  builder: (context) => TextButton(
                    key: const Key('go'),
                    onPressed: () => openPlace<void>(
                      context,
                      (_) => ConnectedAppsPage(api: api),
                    ),
                    child: const Text('go'),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
      view: const Size(1280, 800),
    );
    await tapIn(tester, const Key('go'));
    await tapIn(tester, _connect);
    expect(api.gateOpen, isTrue);
    editing.value = true;
    await settle(tester);
    expect(api.gateOpen, isFalse);
    editing.value = false;
    await settle(tester);
    expect(find.byKey(_connect), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  // The alarm and MOB screens are drawn above the Navigator: the page's
  // route stays current under them.

  const dragging = AnchorStateDto(
    kind: AnchorStateKind.dragging,
    isAlarm: true,
    distanceM: 60,
    bearingDeg: 0,
  );

  /// The app with Connected apps open and waiting: in the sidebar of a
  /// wide window, or as a page on a phone.
  Future<void> inApp(WidgetTester tester, Variant v, bool isWide) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = isWide ? const Size(1280, 800) : phone;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
        initialMode: v.mode,
      ),
    );
    await settle(tester);
    if (isWide) {
      await tapIn(tester, const Key('menuPlace_settings'));
      await tapIn(tester, const Key('settingsRow_apps'));
    } else {
      unawaited(
        openPlace<void>(
          tester.element(find.byType(ChartScreen)),
          (_) => ConnectedAppsPage(api: api),
        ),
      );
      await settle(tester);
    }
    await tapIn(tester, _connect);
    expect(api.gateOpen, isTrue);
  }

  for (final isWide in [true, false]) {
    final layout = isWide ? 'wide' : 'narrow';
    for (final (screen, shown, raise) in [
      (
        'alarm',
        find.byKey(const Key('alarmScreen')),
        () => api.emitAnchor(dragging),
      ),
      ('MOB', find.byType(MobScreen), () => api.markMob()),
    ]) {
      _each('the $screen screen shuts the gate, $layout', (tester, v) async {
        await inApp(tester, v, isWide);
        api.emitRequest();
        await settle(tester);
        raise();
        await settle(tester);
        expect(shown, findsOneWidget);
        expect(api.gateOpen, isFalse);

        // Behind the screen the page is back at its button, which does
        // not open the gate (a key press could still reach it).
        final button = find.byKey(_connect, skipOffstage: false);
        expect(button, findsOneWidget);
        expect(find.byKey(_allow, skipOffstage: false), findsNothing);
        final calls = api.gateCalls.length;
        tester.widget<OutlinedButton>(button).onPressed!();
        await settle(tester);
        expect(api.gateOpen, isFalse);
        expect(api.gateCalls, hasLength(calls));
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox());
      });
    }
  }

  _each('a dialog on the app closes the gate, wide', (tester, v) async {
    await wide(tester, v);
    unawaited(
      showDialog<void>(
        context: tester.element(find.byType(ChartScreen)),
        builder: (_) => const AlertDialog(title: Text('Over')),
      ),
    );
    await settle(tester);
    expect(api.gateOpen, isFalse);
    expect(tester.takeException(), isNull);
  });

  _each('a page on top closes the gate, narrow', (tester, v) async {
    await inApp(tester, v, false);
    unawaited(
      openPlace<void>(
        tester.element(find.byType(ConnectedAppsPage)),
        (_) => const Scaffold(),
      ),
    );
    await settle(tester);
    expect(api.gateOpen, isFalse);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox());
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
      find.byKey(const Key('requestName')),
      find.byKey(const Key('requestCode')),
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
