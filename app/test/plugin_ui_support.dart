// SPDX-License-Identifier: GPL-3.0-or-later

// What the plugin screen tests share: every case runs in Compact and
// Comfortable, with the Linux and the Android density rules, in Day and
// Night; the tap-target floor; "no white in Night" by looking at the pixels;
// and the offers and plugins the fake engine is given.

import 'dart:ui' as ui;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

/// One way to run a screen.
class Variant {
  const Variant(this.density, this.linux, this.mode);
  final UiDensity density;
  final bool linux;
  final ColourModeDto mode;

  double get floor => density == UiDensity.compact ? 40 : 48;
  bool get night => mode == ColourModeDto.night;
  String get name =>
      '${density.name}_${linux ? 'linux' : 'android'}_${mode.name}';
}

final variants = [
  for (final linux in [false, true])
    for (final density in UiDensity.values)
      for (final mode in [ColourModeDto.day, ColourModeDto.night])
        Variant(density, linux, mode),
];

/// A narrow phone: the hardest width for rows and buttons.
const phone = Size(360, 700);

/// Run [body] once for each variant, with the platform set for it.
void eachVariant(
  String name,
  Future<void> Function(WidgetTester tester, Variant v) body,
) {
  for (final v in variants) {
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

const shot = Key('shot');

Future<void> pumpPage(
  WidgetTester tester,
  Variant v,
  Widget home, {
  Size view = phone,
}) async {
  tester.view.physicalSize = view;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      theme: DhruvaTheme.of(v.mode, density: v.density),
      builder: (context, child) => RepaintBoundary(key: shot, child: child),
      home: home,
    ),
  );
  await tester.pump(const Duration(milliseconds: 100));
}

/// Every tap target on screen is at least [min] square (what is scrolled
/// out of view is not a target just now).
void expectFloor(WidgetTester tester, double min, String where) {
  final view = tester.view.physicalSize / tester.view.devicePixelRatio;
  final screen = Offset.zero & view;
  final targets = [
    ...find.byType(ButtonStyleButton).evaluate(),
    ...find.byType(IconButton).evaluate(),
    ...find.byType(Switch).evaluate(),
    // A predicate: a page row's ink is an InkWell of its own kind.
    ...find.byWidgetPredicate((w) => w is InkWell).evaluate(),
  ];
  expect(targets, isNotEmpty, reason: where);
  for (final e in targets) {
    final rect = tester.getRect(find.byElementPredicate((x) => x == e));
    if (!screen.overlaps(rect)) continue;
    expect(rect.width, greaterThanOrEqualTo(min), reason: '$where: $rect');
    expect(rect.height, greaterThanOrEqualTo(min), reason: '$where: $rect');
  }
}

/// In Night nothing on screen is white: the rendered pixels are red or
/// grey on black.
Future<void> expectNoWhite(WidgetTester tester, Variant v) async {
  if (!v.night) return;
  final boundary = tester.renderObject<RenderRepaintBoundary>(find.byKey(shot));
  final bytes = await tester.runAsync(() async {
    final image = await boundary.toImage();
    final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    image.dispose();
    return data!.buffer.asUint8List();
  });
  var white = 0;
  for (var i = 0; i + 3 < bytes!.length; i += 4) {
    if (bytes[i + 3] > 0 &&
        bytes[i] > 235 &&
        bytes[i + 1] > 235 &&
        bytes[i + 2] > 235) {
      white++;
    }
  }
  expect(white, 0, reason: 'white pixels in Night');
}

/// In Night nothing on screen is grey either: what Flutter would draw in its
/// own colours.
Future<void> expectNoGrey(WidgetTester tester, Variant v) async {
  if (!v.night) return;
  final boundary = tester.renderObject<RenderRepaintBoundary>(find.byKey(shot));
  final bytes = await tester.runAsync(() async {
    final image = await boundary.toImage();
    final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    image.dispose();
    return data!.buffer.asUint8List();
  });
  var grey = 0;
  for (var i = 0; i + 3 < bytes!.length; i += 4) {
    final r = bytes[i], g = bytes[i + 1], b = bytes[i + 2];
    if (bytes[i + 3] > 0 && r > 40 && g > r * 0.75 && b > r * 0.75) grey++;
  }
  expect(grey, 0, reason: 'grey pixels in Night');
}

// ---- what the fake engine is given ----

const ringsId = 'org.example.rings';
const _mib = 1024 * 1024;

PluginManifestDto manifestOf({
  String id = ringsId,
  String name = 'Range rings',
  String version = '1.2.0',
  String author = 'Ana Author',
  String? icon,
  List<PermissionDto> permissions = const [
    PermissionDto.position,
    PermissionDto.network,
    PermissionDto.notices,
  ],
  List<String> hosts = const ['api.example.org', 'tiles.example.org'],
  int memoryMib = 64,
  int storageMib = 16,
}) => PluginManifestDto(
  id: id,
  name: name,
  version: version,
  api: '0.2.0',
  author: author,
  icon: icon,
  licence: 'MIT',
  source: 'https://example.org/rings',
  description: 'Draws rings round the boat.',
  permissions: [
    for (final p in permissions)
      PluginPermissionDto(
        permission: p,
        reason: 'Reason for ${p.name}',
        granted: true,
      ),
  ],
  hosts: hosts,
  memoryBytes: memoryMib * _mib,
  storageBytes: storageMib * _mib,
);

InstallOfferDto offerOf({
  int token = 1,
  PluginManifestDto? manifest,
  bool signed = false,
  String? fingerprint,
  TrustDto trust = TrustDto.newPlugin,
  List<PermissionDto>? newPermissions,
  List<String>? newHosts,
  int? memoryRaisedFromBytes,
  int? storageRaisedFromBytes,
  bool positionAndNetwork = true,
}) {
  final m = manifest ?? manifestOf();
  return InstallOfferDto(
    token: token,
    manifest: m,
    signed: signed,
    keyFingerprint: fingerprint,
    trust: trust,
    newPermissions:
        newPermissions ?? [for (final p in m.permissions) p.permission],
    newHosts: newHosts ?? m.hosts,
    memoryRaisedFromBytes: memoryRaisedFromBytes,
    storageRaisedFromBytes: storageRaisedFromBytes,
    positionAndNetwork: positionAndNetwork,
  );
}

/// Install [offer] into [api] as the engine would.
Future<void> installInto(
  FakeEngineApi api,
  InstallOfferDto offer, {
  bool turnOn = true,
  bool acceptNewKey = false,
}) async {
  api.nextOffer = offer;
  final o = await api.pluginInspect(Uint8List(3));
  await api.pluginInstall(o.token, turnOn: turnOn, acceptNewKey: acceptNewKey);
}

/// A fake that records every install try and can make the first fail.
class RecordingApi extends FakeEngineApi {
  final installs = <({int token, bool turnOn, bool acceptNewKey})>[];
  BridgeError? failNext;

  @override
  Future<void> pluginInstall(
    int token, {
    required bool turnOn,
    bool acceptNewKey = false,
  }) async {
    installs.add((token: token, turnOn: turnOn, acceptNewKey: acceptNewKey));
    final e = failNext;
    if (e != null) {
      failNext = null;
      throw e;
    }
    return super.pluginInstall(
      token,
      turnOn: turnOn,
      acceptNewKey: acceptNewKey,
    );
  }
}
