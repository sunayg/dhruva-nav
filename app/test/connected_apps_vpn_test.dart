// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Connected apps → Allow over a VPN: the switch, what Dhruva's
// MCP server says, and connecting an app on another device. Each case runs
// in both sizes.

import 'package:dhruva/alarm/full_screen_scope.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/connected_apps_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _connect = Key('connectAppButton');
const _switch = Key('vpnSwitch');
const _here = Key('onComputerButton');
const _there = Key('onDeviceButton');
const _showKey = Key('showKeyButton');
const _allow = Key('allowButton');
const _refuse = Key('refuseButton');

const _url = 'http://100.101.2.3:8725/mcp';
const _key = '7k3m-q2xd-9f4h-b6np-3rtv-c8wz-5jgs';
const _onLine =
    'On 100.101.2.3 (tailscale0). Works with Dhruva closed, '
    'until you restart this computer. It may stop when you log out. To be '
    'sure, turn this off.';
const _forwarded =
    'Something on this computer, such as Tailscale Funnel, is passing calls '
    'on to Dhruva. They are refused. Turn it off.';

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

VpnStatus _status(
  VpnServerState state, {
  List<VpnChoice> choices = const [],
  bool forwarded = false,
}) => VpnStatus(state: state, choices: choices, forwarded: forwarded);

ConnectedApp _app(String id, String name, {bool overVpn = false}) =>
    ConnectedApp(
      id: id,
      name: name,
      routes: false,
      position: false,
      overVpn: overVpn,
      plugins: const [],
    );

/// The next second, when the page asks the server again.
Future<void> _poll(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 1));
  await tester.pumpAndSettle();
}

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

  /// The switch on, a key made for an app on another device.
  Future<void> showKey(WidgetTester tester) async {
    api.vpn = api.vpnWhenOn;
    await _poll(tester);
    await _tap(tester, _connect);
    await _tap(tester, _there);
    await _tap(tester, _showKey);
  }

  _each('the switch is off at first and no address shows', (tester, v) async {
    await pumpApps(tester, v);
    expect(find.text('Allow over a VPN'), findsOneWidget);
    expect(
      find.text('Lets AI apps on your other devices ask, over your own VPN.'),
      findsOneWidget,
    );
    expect(tester.widget<Switch>(find.byKey(_switch)).value, isFalse);
    expect(find.textContaining('100.101.2.3'), findsNothing);
    expect(find.byKey(const Key('vpnStatus')), findsNothing);
    // Connecting is as before: no choice of device.
    await _tap(tester, _connect);
    expect(find.byKey(_there), findsNothing);
    expect(find.byKey(const Key('appLine')), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  _each('each state shows its own line', (tester, v) async {
    await pumpApps(tester, v);
    await _tap(tester, _switch);
    expect(api.gateCalls, ['vpn true']);
    expect(tester.widget<Switch>(find.byKey(_switch)).value, isTrue);
    expect(find.text(_onLine), findsOneWidget);
    for (final (state, line) in [
      (VpnServerState.starting, 'Starting…'),
      (VpnServerState.noVpn, 'No VPN found. Turn on Tailscale or another VPN.'),
      (VpnServerState.portInUse, 'Another program is using port 8725.'),
      (
        VpnServerState.failed,
        "Dhruva's MCP server stopped. Turn this off and on again.",
      ),
    ]) {
      api.vpn = _status(state);
      await _poll(tester);
      expect(find.text(line), findsOneWidget, reason: '$state');
      expect(find.text(_onLine), findsNothing);
    }
  });

  _each('a VPN that is not Tailscale waits for the tap', (tester, v) async {
    api.vpn = _status(
      VpnServerState.choose,
      choices: const [
        VpnChoice(device: 'wg0', address: '10.8.0.2'),
        VpnChoice(device: 'tun0', address: '10.9.0.6'),
      ],
    );
    await pumpApps(tester, v);
    expect(find.text('Which VPN is your own?'), findsOneWidget);
    expect(find.text('tun0  10.9.0.6'), findsOneWidget);
    await _poll(tester);
    expect(api.gateCalls, isEmpty);
    await _tap(tester, const Key('vpnChoice_wg0_10.8.0.2'));
    // The pick goes with the address it was shown with.
    expect(api.gateCalls, ['vpn true wg0 10.8.0.2']);
    expect(find.text('Which VPN is your own?'), findsNothing);
  });

  _each('another device: name, then address, header and key', (
    tester,
    v,
  ) async {
    api.apps = [_app('a', 'Phone app', overVpn: true)];
    api.vpn = api.vpnWhenOn;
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
    await _tap(tester, _connect);
    expect(find.byKey(_here), findsOneWidget);
    expect(find.byKey(const Key('appLine')), findsNothing);
    await _tap(tester, _there);
    final name = tester.widget<TextField>(
      find.byKey(const Key('phoneNameField')),
    );
    expect(name.controller!.text, 'Phone app 2');
    expect(find.textContaining(_key), findsNothing);
    await tester.enterText(find.byKey(const Key('phoneNameField')), 'My phone');
    await tester.pump();
    await _tap(tester, _showKey);
    expect(api.gateCalls, ['open', 'key My phone']);
    expect(
      find.text(
        'In the AI app on your phone, add an MCP server (Streamable HTTP):',
      ),
      findsOneWidget,
    );
    expect(find.text('Address'), findsOneWidget);
    expect(find.text(_url), findsOneWidget);
    expect(find.text('Header'), findsOneWidget);
    expect(find.text('Authorization'), findsOneWidget);
    expect(find.text('Value'), findsOneWidget);
    expect(find.text('Bearer $_key'), findsOneWidget);
    expect(find.text('This key is shown once.'), findsOneWidget);
    expect(find.textContaining('Open for '), findsOneWidget);
    expect(find.text('Waiting for the app…'), findsOneWidget);
    await _tap(tester, const Key('copyAddressButton'));
    expect(copied, _url);
    await _tap(tester, const Key('copyValueButton'));
    expect(copied, 'Bearer $_key');
    expect(tester.takeException(), isNull);
  });

  _each('on this computer is as before', (tester, v) async {
    api.vpn = api.vpnWhenOn;
    await pumpApps(tester, v);
    await _tap(tester, _connect);
    await _tap(tester, _here);
    expect(find.byKey(const Key('appLine')), findsOneWidget);
    expect(api.gateCalls, ['open']);
  });

  _each('Cancel goes back, and the key is gone', (tester, v) async {
    const cancel = Key('cancelConnectButton');
    api.vpn = api.vpnWhenOn;
    await pumpApps(tester, v);
    for (final where in [_here, _there]) {
      await _tap(tester, _connect);
      expect(find.byKey(cancel), findsNothing, reason: 'nothing picked yet');
      await _tap(tester, where);
      if (where == _there) await _tap(tester, _showKey);
      api.gateCalls.clear();
      await tester.ensureVisible(find.byKey(cancel));
      await tester.pumpAndSettle();
      expectFloor(tester, v.floor, 'cancel');
      await _tap(tester, cancel);
      expect(api.gateCalls, ['close']);
      expect(find.byKey(_connect), findsOneWidget);
      expect(find.textContaining(api.vpnKey), findsNothing);
      expect(find.byKey(const Key('appLine')), findsNothing);
      expect(tester.takeException(), isNull);
    }
  });

  _each('the key is gone after leaving, allowing or time out', (
    tester,
    v,
  ) async {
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
    final key = find.textContaining(_key);

    // Leaving.
    await _tap(tester, const Key('go'));
    await showKey(tester);
    expect(key, findsOneWidget);
    await _tap(tester, const Key('backButton'));
    await _tap(tester, const Key('go'));
    expect(key, findsNothing);
    await _tap(tester, _connect);
    expect(key, findsNothing);
    expect(find.byKey(_there), findsOneWidget);
    await _tap(tester, const Key('backButton'));

    // Time out, by the page's clock and by the engine's word.
    await _tap(tester, const Key('go'));
    await showKey(tester);
    await tester.pump(const Duration(minutes: 11));
    await tester.pumpAndSettle();
    expect(key, findsNothing);
    await showKey(tester);
    api.emitGate(
      const GateEvent(kind: GateEventKind.closed, id: '', name: '', code: ''),
    );
    await tester.pumpAndSettle();
    expect(key, findsNothing);

    // Allowing.
    await showKey(tester);
    api.emitRequest(name: 'Phone app', device: '100.101.2.4');
    await tester.pumpAndSettle();
    await _tap(tester, _allow);
    expect(key, findsNothing);
    expect(find.byKey(_connect), findsOneWidget);

    // Refusing: that key no longer works.
    await showKey(tester);
    api.emitRequest(name: 'Phone app 2', device: '100.101.2.4');
    await tester.pumpAndSettle();
    await _tap(tester, _refuse);
    expect(key, findsNothing);
    expect(find.byKey(_showKey), findsOneWidget);
  });

  _each('the key is gone when an alarm covers the page', (tester, v) async {
    final alarm = ValueNotifier(false);
    addTearDown(alarm.dispose);
    await pumpPage(
      tester,
      v,
      ValueListenableBuilder<bool>(
        valueListenable: alarm,
        builder: (context, up, _) => FullScreenAlarmScope(
          up: up,
          child: ConnectedAppsPage(api: api),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await showKey(tester);
    alarm.value = true;
    await tester.pumpAndSettle();
    expect(find.textContaining(_key), findsNothing);
    expect(api.gateOpen, isFalse);
    // Nothing is asked of the server while the page is out of sight.
    final calls = api.vpnStatusCalls;
    await tester.pump(const Duration(seconds: 5));
    expect(api.vpnStatusCalls, calls);
    alarm.value = false;
    await _poll(tester);
    expect(api.vpnStatusCalls, greaterThan(calls));
  });

  _each('the request shows the name, code and device, switches off', (
    tester,
    v,
  ) async {
    await pumpApps(tester, v);
    await showKey(tester);
    api.emitRequest(name: 'Phone app', code: '5309', device: '100.101.2.4');
    await tester.pumpAndSettle();
    expect(find.text('AI app “Phone app” wants to connect.'), findsOneWidget);
    expect(find.text('5309'), findsOneWidget);
    expect(
      find.text("From 100.101.2.4. Check it in the phone's VPN app."),
      findsOneWidget,
    );
    for (final key in ['requestRoutesSwitch', 'requestPositionSwitch']) {
      expect(tester.widget<Switch>(find.byKey(Key(key))).value, isFalse);
    }
    expect(find.textContaining(_key), findsNothing);
    expect(tester.takeException(), isNull);
    await _tap(tester, _allow);
    expect(api.gateCalls, contains('answer req1 true false false'));
    expect(find.text('Over a VPN'), findsOneWidget);
  });

  _each('switched off elsewhere, a phone request leaves the page', (
    tester,
    v,
  ) async {
    await pumpApps(tester, v);
    await showKey(tester);
    api.emitRequest(device: '100.101.2.4');
    await tester.pumpAndSettle();
    api.vpn = FakeEngineApi.vpnOff;
    await _poll(tester);
    expect(find.byKey(_allow), findsNothing);
    expect(find.textContaining(_key), findsNothing);
    expect(find.byKey(_connect), findsOneWidget);
    expect(api.gateOpen, isFalse);
  });

  _each('turning off asks nothing and marks the apps', (tester, v) async {
    api.apps = [_app('a', 'Laptop app'), _app('b', 'My phone', overVpn: true)];
    api.vpn = api.vpnWhenOn;
    await pumpApps(tester, v);
    expect(find.text('Over a VPN'), findsOneWidget);
    await showKey(tester);
    await _tap(tester, _switch);
    expect(find.byType(Dialog), findsNothing);
    expect(api.gateCalls.last, 'vpn false');
    // A phone can't connect now.
    expect(find.textContaining(_key), findsNothing);
    expect(api.gateOpen, isFalse);
    expect(find.text('Over a VPN, which is off'), findsOneWidget);
    expect(find.text('Over a VPN'), findsNothing);
    expect(
      find.text(
        'Apps that came over a VPN stay in the list. '
        'Turn this on to let them in again.',
      ),
      findsOneWidget,
    );
  });

  _each('a server that will not stop is told', (tester, v) async {
    api.vpn = api.vpnWhenOn;
    await pumpApps(tester, v);
    const why = "Dhruva's MCP server did not stop. Restart this computer.";
    api.vpnError = const BridgeError(kind: BridgeErrorKind.busy, message: why);
    await _tap(tester, _switch);
    expect(find.text(why), findsOneWidget);
    expect(tester.widget<Switch>(find.byKey(_switch)).value, isFalse);
    await _poll(tester);
    expect(find.text(why), findsOneWidget);
  });

  _each('a forwarded call is told', (tester, v) async {
    api.vpn = api.vpnWhenOn;
    await pumpApps(tester, v);
    expect(find.text(_forwarded), findsNothing);
    api.vpn = _status(VpnServerState.listening, forwarded: true);
    await _poll(tester);
    expect(find.text(_forwarded), findsOneWidget);
  });

  _each('key and address wrap at text scale 2, buttons stay', (
    tester,
    v,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await pumpApps(tester, v);
    await showKey(tester);
    for (final (text, button) in [
      (_url, 'copyAddressButton'),
      ('Bearer $_key', 'copyValueButton'),
    ]) {
      await tester.ensureVisible(find.byKey(Key(button)));
      await tester.pump();
      final shown = tester.getRect(find.text(text));
      final copy = tester.getRect(find.byKey(Key(button)));
      expect(shown.right, lessThanOrEqualTo(copy.left));
      expect(copy.right, lessThanOrEqualTo(phone.width));
      expect(copy.width, greaterThanOrEqualTo(v.floor));
      expect(copy.height, greaterThanOrEqualTo(v.floor));
    }
    api.vpn = _status(
      VpnServerState.choose,
      choices: const [
        VpnChoice(device: 'wireguard-home', address: 'fd00:1234:5678:9abc::2'),
      ],
    );
    await _poll(tester);
    await tester.ensureVisible(
      find.byKey(const Key('vpnChoice_wireguard-home_fd00:1234:5678:9abc::2')),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  _each('no white at night, tap targets hold', (tester, v) async {
    api.apps = [_app('a', 'My phone', overVpn: true)];
    await pumpApps(tester, v);
    Future<void> check(String where) async {
      expectFloor(tester, v.floor, where);
      await expectNoWhite(tester, v);
      expect(tester.takeException(), isNull, reason: where);
    }

    Future<void> see(Key key) async {
      await tester.ensureVisible(find.byKey(key));
      await tester.pumpAndSettle();
    }

    await see(_switch);
    await check('off');
    api.vpn = api.vpnWhenOn;
    await _poll(tester);
    await _tap(tester, _connect);
    await see(_there);
    await check('which device');
    await _tap(tester, _there);
    await see(_showKey);
    await check('name');
    await _tap(tester, _showKey);
    await see(const Key('copyValueButton'));
    await check('key');
    api.vpn = _status(
      VpnServerState.choose,
      choices: const [VpnChoice(device: 'wg0', address: '10.8.0.2')],
      forwarded: true,
    );
    await _poll(tester);
    await see(const Key('vpnChoice_wg0_10.8.0.2'));
    await check('choose');
    api.emitRequest(device: '100.101.2.4');
    await tester.pumpAndSettle();
    await see(_allow);
    await check('request');
  });
}
