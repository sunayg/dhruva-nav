// SPDX-License-Identifier: GPL-3.0-or-later

// The install screen: what it says before Install, for a new plugin, an
// update, an unsigned file and a different author, in both sizes, Linux and
// Android density, Day and Night.

import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/install_screen.dart';
import 'package:dhruva/plugins/plugin_widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'plugin_ui_support.dart';

const _warningTitle = 'Not signed. Maker unknown.';
const _otherMakerTitle = 'Maker unknown.';
const _warningBody = 'Install only if you trust where it came from.';
const _differentBody =
    'Signed by a different author than your version. Install only if you '
    'trust it.';
// A permission's title says what it may do; the plugin says what for.
const _permissionTitles = {
  PermissionDto.chartQuery: 'Check your charts',
  PermissionDto.fieldsRead: "Read other plugins' data",
  PermissionDto.files: 'Open files you pick',
  PermissionDto.position: 'See your position',
  PermissionDto.propose:
      'Suggest routes, marks and tracks. You approve each one.',
  PermissionDto.routesRead: 'Read your routes, marks and tracks',
};

const _fingerprint = 'a1b2 c3d4 e5f6 0718 293a 4b5c 6d7e 8f90';

void main() {
  late RecordingApi api;
  InstallResult? result;

  test('the permission titles', () {
    for (final MapEntry(:key, :value) in _permissionTitles.entries) {
      expect(permissionWords(key), value);
    }
  });

  setUp(() {
    api = RecordingApi();
    result = null;
  });
  tearDown(() => api.close());

  /// A page with a button that opens the install screen, as the Plugins
  /// screen does, and keeps what the screen answers.
  Future<void> show(
    WidgetTester tester,
    Variant v,
    InstallOfferDto offer,
  ) async {
    await pumpPage(
      tester,
      v,
      Builder(
        builder: (context) => Scaffold(
          body: Center(
            child: TextButton(
              key: const Key('open'),
              onPressed: () async {
                result = await Navigator.of(context).push(
                  MaterialPageRoute<InstallResult>(
                    builder: (_) => InstallScreen(api: api, offer: offer),
                  ),
                );
              },
              child: const Text('open'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('open')));
    await tester.pumpAndSettle();
  }

  double y(WidgetTester tester, Finder f) => tester.getTopLeft(f).dy;

  Future<void> openDetails(WidgetTester tester) async {
    final details = find.byKey(const Key('installDetails'));
    await tester.ensureVisible(details);
    await tester.pumpAndSettle();
    await tester.tap(details);
    await tester.pumpAndSettle();
  }

  eachVariant('new_permissions_shown_and_grantable on the install screen', (
    tester,
    v,
  ) async {
    final offer = offerOf(
      manifest: manifestOf(
        permissions: const [PermissionDto.fieldsRead, PermissionDto.chartQuery],
        hosts: const [],
      ),
      positionAndNetwork: false,
    );
    api.nextOffer = offer;
    await api.pluginInspect(Uint8List(3));
    await show(tester, v, offer);
    expect(tester.takeException(), isNull);
    // Each one in plain words, with the plugin's own reason.
    expect(find.text("Read other plugins' data"), findsOneWidget);
    expect(find.text('Reason for fieldsRead'), findsOneWidget);
    expect(find.text('Check your charts'), findsOneWidget);
    expect(find.text('Reason for chartQuery'), findsOneWidget);
    expectFloor(tester, v.floor, 'new permissions ${v.name}');
    await expectNoWhite(tester, v);
    await tester.scrollUntilVisible(
      find.byKey(const Key('installButton')),
      200,
    );
    await tester.tap(find.byKey(const Key('installButton')));
    await tester.pumpAndSettle();
    expect(api.installs.single.turnOn, isTrue);
    // Installed with both granted: the plugin's page can turn each off.
    final p = (await api.plugins()).single;
    expect(
      [for (final x in p.permissions) (x.permission, x.granted)],
      [(PermissionDto.fieldsRead, true), (PermissionDto.chartQuery, true)],
    );
  });

  eachVariant('unsigned install shows warning and permissions before Install', (
    tester,
    v,
  ) async {
    final offer = offerOf();
    api.nextOffer = offer;
    await api.pluginInspect(Uint8List(3));
    await show(tester, v, offer);
    expect(tester.takeException(), isNull);

    expect(find.text(_warningTitle), findsOneWidget);
    expect(find.text(_warningBody), findsOneWidget);
    expect(find.text(_differentBody), findsNothing);
    // The permissions, in plain words with the plugin's reason.
    expect(find.text('See your position'), findsOneWidget);
    expect(find.text('Reason for position'), findsOneWidget);
    expect(find.text('Use the internet'), findsOneWidget);
    expect(find.text('Reason for network'), findsOneWidget);
    expect(find.text('Show notices'), findsOneWidget);
    // And they come before the Install button.
    final install = find.byKey(const Key('installButton'));
    await tester.scrollUntilVisible(install, 200);
    expect(y(tester, find.text(_warningTitle)), lessThan(y(tester, install)));
    expect(
      y(tester, find.text('See your position')),
      lessThan(y(tester, install)),
    );
    // Said once, by the warning.
    expect(find.text('Not signed'), findsNothing);
    // The button is in view from the start, the warning over it.
    expect(tester.getRect(install).bottom, lessThanOrEqualTo(phone.height));
    expect(
      tester.getRect(find.text(_warningTitle)).bottom,
      lessThanOrEqualTo(tester.getRect(install).top),
    );

    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'unsigned install');
    await expectNoWhite(tester, v);

    // "Turn on now" is on by default; Install does not accept a new key.
    expect(
      tester.widget<Switch>(find.byKey(const Key('turnOnNowSwitch'))).value,
      isTrue,
    );
    await tester.tap(install);
    await tester.pumpAndSettle();
    expect(api.installs.single.turnOn, isTrue);
    expect(api.installs.single.acceptNewKey, isFalse);
    expect(result, InstallResult.installed);
  });

  eachVariant('turn on now can be left off', (tester, v) async {
    final offer = offerOf(signed: true, fingerprint: _fingerprint);
    api.nextOffer = offer;
    await api.pluginInspect(Uint8List(3));
    await show(tester, v, offer);
    final sw = find.byKey(const Key('turnOnNowSwitch'));
    await tester.scrollUntilVisible(sw, 200);
    await tester.tap(sw);
    await tester.pump();
    final install = find.byKey(const Key('installButton'));
    await tester.scrollUntilVisible(install, 200);
    await tester.tap(install);
    await tester.pumpAndSettle();
    expect(api.installs.single.turnOn, isFalse);
    expect((await api.plugins()).single.state, PluginStateDto.off);
  });

  eachVariant('signed install shows the key and no warning', (tester, v) async {
    final offer = offerOf(signed: true, fingerprint: _fingerprint);
    await show(tester, v, offer);
    expect(find.text(_warningTitle), findsNothing);
    expect(find.text(_warningBody), findsNothing);
    await openDetails(tester);
    expect(find.textContaining(_fingerprint), findsOneWidget);
    expect(find.text('Range rings'), findsWidgets);
    expect(find.textContaining('1.2.0'), findsWidgets);
    expect(find.textContaining('Ana Author'), findsWidgets);
    expect(find.textContaining('MIT'), findsWidgets);
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'signed install');
    await expectNoWhite(tester, v);
  });

  eachVariant('update shows only new permissions', (tester, v) async {
    final offer = offerOf(
      signed: true,
      fingerprint: _fingerprint,
      trust: TrustDto.sameKey,
      newPermissions: [PermissionDto.network],
      newHosts: ['tiles.example.org'],
    );
    await show(tester, v, offer);
    expect(find.text('New in this version:'), findsOneWidget);
    expect(find.text('Use the internet'), findsOneWidget);
    expect(find.text('Reason for network'), findsOneWidget);
    expect(find.text('See your position'), findsNothing);
    expect(find.text('Show notices'), findsNothing);
    expect(find.textContaining('tiles.example.org'), findsWidgets);
    expect(find.text(_warningTitle), findsNothing);
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'update');
    await expectNoWhite(tester, v);
  });

  eachVariant('update shows higher memory and storage as new', (
    tester,
    v,
  ) async {
    final offer = offerOf(
      signed: true,
      fingerprint: _fingerprint,
      trust: TrustDto.sameKey,
      manifest: manifestOf(memoryMib: 256, storageMib: 512),
      newPermissions: [],
      newHosts: [],
      memoryRaisedFromBytes: 64 * 1024 * 1024,
      storageRaisedFromBytes: 16 * 1024 * 1024,
      positionAndNetwork: false,
    );
    api.nextOffer = offer;
    await api.pluginInspect(Uint8List(3));
    await show(tester, v, offer);
    expect(find.text('New in this version:'), findsOneWidget);
    expect(find.text('Memory: 67 MB \u2192 268 MB'), findsOneWidget);
    expect(find.text('Storage: 17 MB \u2192 537 MB'), findsOneWidget);
    expect(find.text(_warningTitle), findsNothing);
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'update with more memory and storage');
    await expectNoWhite(tester, v);
    // Install is still one press, at full size.
    final install = find.byKey(const Key('installButton'));
    await tester.scrollUntilVisible(install, 200);
    await tester.tap(install);
    await tester.pumpAndSettle();
    expect(api.installs.single.token, offer.token);
    expect(result, InstallResult.installed);
  });

  eachVariant('update with only more memory lists only memory', (
    tester,
    v,
  ) async {
    final offer = offerOf(
      signed: true,
      fingerprint: _fingerprint,
      trust: TrustDto.sameKey,
      manifest: manifestOf(memoryMib: 128),
      newPermissions: [],
      newHosts: [],
      memoryRaisedFromBytes: 64 * 1024 * 1024,
      positionAndNetwork: false,
    );
    await show(tester, v, offer);
    expect(find.text('Memory: 67 MB \u2192 134 MB'), findsOneWidget);
    expect(find.textContaining('Storage:'), findsNothing);
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'update with more memory');
    await expectNoWhite(tester, v);
  });

  eachVariant('a new plugin does not list its limits as raised', (
    tester,
    v,
  ) async {
    await show(tester, v, offerOf());
    expect(find.textContaining('Memory:'), findsNothing);
    expect(find.textContaining('Storage:'), findsNothing);
    await openDetails(tester);
    expect(
      find.text('Asks for up to 67 MB of memory and 17 MB of storage.'),
      findsOneWidget,
    );
    expect(find.textContaining('MiB'), findsNothing);
  });

  eachVariant('update with nothing new leaves the list out', (tester, v) async {
    final offer = offerOf(
      signed: true,
      fingerprint: _fingerprint,
      trust: TrustDto.sameKey,
      newPermissions: [],
      newHosts: [],
      positionAndNetwork: false,
    );
    await show(tester, v, offer);
    expect(find.text('New in this version:'), findsNothing);
    expect(find.textContaining('permissions'), findsNothing);
    expect(find.text('See your position'), findsNothing);
    expect(find.widgetWithText(FilledButton, 'Update'), findsOneWidget);
  });

  eachVariant('unsigned update gets the same warning', (tester, v) async {
    final offer = offerOf(
      trust: TrustDto.unsignedUpdate,
      newPermissions: [PermissionDto.notices],
      newHosts: [],
    );
    await show(tester, v, offer);
    expect(find.text(_warningTitle), findsOneWidget);
    expect(find.text(_differentBody), findsNothing);
    expect(find.text('Show notices'), findsOneWidget);
    expect(find.text('See your position'), findsNothing);
    expectFloor(tester, v.floor, 'unsigned update');
    await expectNoWhite(tester, v);
  });

  eachVariant(
    'a different author is warned about and accepted only on Install',
    (tester, v) async {
      final offer = offerOf(
        trust: TrustDto.differentKey,
        signed: true,
        fingerprint: _fingerprint,
        newPermissions: [PermissionDto.notices],
        newHosts: [],
      );
      api.nextOffer = offer;
      await api.pluginInspect(Uint8List(3));
      await show(tester, v, offer);
      expect(find.text(_otherMakerTitle), findsOneWidget);
      // This file is signed: nothing says it is not.
      expect(find.text(_warningTitle), findsNothing);
      expect(find.text(_differentBody), findsOneWidget);
      expect(find.text(_warningBody), findsNothing);
      expect(find.textContaining('not signed'), findsNothing);
      await openDetails(tester);
      expect(find.textContaining(_fingerprint), findsOneWidget);
      expect(
        api.installs,
        isEmpty,
        reason: 'seeing the warning installs nothing',
      );
      expect(tester.takeException(), isNull);
      expectFloor(tester, v.floor, 'different key');
      await expectNoWhite(tester, v);

      final install = find.byKey(const Key('installButton'));
      await tester.scrollUntilVisible(install, 200);
      await tester.tap(install);
      await tester.pumpAndSettle();
      expect(api.installs.single.acceptNewKey, isTrue);
      expect(result, InstallResult.installed);
    },
  );

  eachVariant('a different author update lists every permission and host', (
    tester,
    v,
  ) async {
    // Nothing is "new", but the new author gets all of it.
    final offer = offerOf(
      trust: TrustDto.differentKey,
      signed: true,
      fingerprint: _fingerprint,
      manifest: manifestOf(
        permissions: [PermissionDto.position, PermissionDto.network],
        hosts: ['api.example.org'],
      ),
      newPermissions: [],
      newHosts: [],
    );
    await show(tester, v, offer);
    expect(find.text('No new permissions.'), findsNothing);
    expect(find.text('See your position'), findsOneWidget);
    expect(find.text('Reason for position'), findsOneWidget);
    expect(find.text('Use the internet'), findsOneWidget);
    expect(find.text('api.example.org'), findsOneWidget);
    expect(
      find.text("It can send your boat's position to: api.example.org"),
      findsOneWidget,
    );
    // The button is pinned at the foot: the list is before what follows it.
    expect(
      y(tester, find.text('See your position')),
      lessThan(y(tester, find.byKey(const Key('turnOnNowSwitch')))),
    );
    expectFloor(tester, v.floor, 'different key, all permissions');
    await expectNoWhite(tester, v);
  });

  eachVariant('position and network line shown', (tester, v) async {
    await show(tester, v, offerOf(signed: true, fingerprint: _fingerprint));
    expect(
      find.text(
        "It can send your boat's position to: api.example.org, "
        'tiles.example.org',
      ),
      findsOneWidget,
    );
    expectFloor(tester, v.floor, 'position line');
    await expectNoWhite(tester, v);
  });

  eachVariant('no position and network line without both', (tester, v) async {
    await show(
      tester,
      v,
      offerOf(
        signed: true,
        fingerprint: _fingerprint,
        positionAndNetwork: false,
      ),
    );
    expect(find.textContaining("boat's position to"), findsNothing);
    // The hosts it asks for are still listed.
    expect(find.textContaining('api.example.org'), findsWidgets);
  });

  eachVariant('a version that is not newer cannot be installed', (
    tester,
    v,
  ) async {
    await show(
      tester,
      v,
      offerOf(
        signed: true,
        fingerprint: _fingerprint,
        trust: TrustDto.downgrade,
      ),
    );
    expect(
      find.text('This version is not newer than the one you have.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('installButton')), findsNothing);
    expectFloor(tester, v.floor, 'downgrade');
    await expectNoWhite(tester, v);
    await tester.tap(find.byKey(const Key('installCancelButton')));
    await tester.pumpAndSettle();
    expect(result, InstallResult.cancelled);
  });

  eachVariant('Cancel installs nothing', (tester, v) async {
    await show(tester, v, offerOf());
    final cancel = find.byKey(const Key('installCancelButton'));
    await tester.scrollUntilVisible(cancel, 200);
    await tester.tap(cancel);
    await tester.pumpAndSettle();
    expect(api.installs, isEmpty);
    expect(result, InstallResult.cancelled);
  });

  eachVariant('a failed install is not tried again with the same offer', (
    tester,
    v,
  ) async {
    final offer = offerOf(signed: true, fingerprint: _fingerprint);
    api.nextOffer = offer;
    await api.pluginInspect(Uint8List(3));
    api.failNext = const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'The plugin could not be installed.',
    );
    await show(tester, v, offer);
    final install = find.byKey(const Key('installButton'));
    await tester.scrollUntilVisible(install, 200);
    await tester.tap(install);
    await tester.pumpAndSettle();
    expect(find.text('The plugin could not be installed.'), findsOneWidget);
    // No Install any more: the offer is used up.
    expect(find.byKey(const Key('installButton')), findsNothing);
    expect(api.installs, hasLength(1));
    final again = find.byKey(const Key('chooseAgainButton'));
    expect(again, findsOneWidget);
    expectFloor(tester, v.floor, 'install failed');
    await expectNoWhite(tester, v);
    await tester.scrollUntilVisible(again, 200);
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(result, InstallResult.again);
    expect(api.installs, hasLength(1));
  });

  eachVariant('double text: the button stays in view, no overflow', (
    tester,
    v,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await show(tester, v, offerOf());
    expect(tester.takeException(), isNull);
    final install = find.byKey(const Key('installButton'));
    expect(tester.getRect(install).bottom, lessThanOrEqualTo(phone.height));
  });
}
