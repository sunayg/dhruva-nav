// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

BigInt mb(num n) => BigInt.from((n * 1000000).round());

PackDto pack(
  String id,
  String name, {
  required num size,
  num? unpacked,
  String? region,
  String? edition,
  PackBoxDto? bbox,
}) => PackDto(
  id: id,
  name: name,
  bytes: mb(size),
  unpackedBytes: mb(unpacked ?? size),
  edition: edition,
  bbox: bbox,
  bboxApprox: false,
  region: region,
);

PackBoxDto box(double w, double s, double e, double n) =>
    PackBoxDto(westDeg: w, southDeg: s, eastDeg: e, northDeg: n);

SourceDto source(
  String id,
  String name,
  SourceFormatDto format,
  List<PackDto> packs, {
  String publisher = 'OpenSeaMap',
  bool official = false,
  bool planningOnly = true,
  String licence = 'CC BY-SA 2.0 · ODbL',
  String? warning,
  String? attribution,
  bool needsReader = false,
  String home = 'https://ftp.gwdg.de/pub/misc/openstreetmap/openseamap/',
}) => SourceDto(
  id: id,
  name: name,
  publisher: publisher,
  home: home,
  format: format,
  official: official,
  planningOnly: planningOnly,
  licence: licence,
  licenceUrl: 'https://example.org/licence',
  attribution: attribution,
  warning: warning,
  needsReader: needsReader,
  packs: packs,
);

const osmCredit = '© OpenStreetMap contributors, © OpenSeaMap';

const osmWarning =
    'OpenSeaMap is for use with other charts and cannot replace official '
    'charts.';

/// The list as the app ships it, cut down: OpenSeaMap in two forms (Baltic,
/// North Sea and Europa1 in both, Adria and Fiji in KAP only), NOAA and a
/// source that needs a newer Dhruva. The shipped list does not mark
/// OpenSeaMap planning only: [osmPlanningOnly] false for that.
List<SourceDto> fixtureSources({bool osmPlanningOnly = true}) => [
  source(
    'osm-kap',
    'OpenSeaMap',
    SourceFormatDto.kap,
    [
      pack(
        'baltic-kap',
        'Baltic',
        size: 815,
        unpacked: 1600,
        region: 'baltic',
        edition: '2026-05-25',
        bbox: box(10, 53, 30, 66),
      ),
      pack(
        'north-sea-kap',
        'North Sea',
        size: 829,
        unpacked: 1700,
        region: 'north-sea',
        edition: '2026-03-02',
        bbox: box(-5, 50, 10, 62),
      ),
      pack(
        'europa1-kap',
        'Europa1',
        size: 2200,
        unpacked: 4300,
        region: 'europa1',
        bbox: box(-30, 30, 45, 72),
      ),
      pack(
        'adria-kap',
        'Adria',
        size: 358,
        unpacked: 700,
        region: 'adria',
        edition: '2026-05-11',
        bbox: box(12, 39, 20, 46),
      ),
      pack(
        'fiji-kap',
        'Fiji',
        size: 120,
        unpacked: 240,
        region: 'fiji',
        bbox: box(170, -20, -170, -10),
      ),
    ],
    warning: osmWarning,
    attribution: osmCredit,
    planningOnly: osmPlanningOnly,
  ),
  source(
    'osm-mbtiles',
    'OpenSeaMap MBTiles',
    SourceFormatDto.mbtiles,
    [
      pack(
        'baltic-mbtiles',
        'Baltic',
        size: 1830,
        region: 'baltic',
        edition: '2026-05-25',
        bbox: box(10, 53, 30, 66),
      ),
      pack(
        'north-sea-mbtiles',
        'North Sea',
        size: 1900,
        region: 'north-sea',
        bbox: box(-5, 50, 10, 62),
      ),
      pack(
        'europa1-mbtiles',
        'Europa1',
        size: 4800,
        region: 'europa1',
        bbox: box(-30, 30, 45, 72),
      ),
    ],
    warning: osmWarning,
    attribution: osmCredit,
    planningOnly: osmPlanningOnly,
  ),
  source(
    'noaa-enc',
    'NOAA ENC',
    SourceFormatDto.s57,
    [
      pack(
        'california',
        'California',
        size: 50,
        unpacked: 120,
        edition: '2026-11-30',
        bbox: box(-125, 32, -114, 42),
      ),
    ],
    publisher: 'NOAA',
    official: true,
    planningOnly: false,
    licence: 'Public domain',
    home: 'https://charts.noaa.gov/ENCs/',
  ),
  source(
    'open-waters',
    'Open Waters Seamap',
    SourceFormatDto.pmtiles,
    const [],
    publisher: 'Open Waters',
    licence: 'CC BY 4.0 / ODbL',
    needsReader: true,
  ),
];

PackCheckDto check({
  num download = 815,
  num unpacked = 1600,
  num free = 23400,
  bool fits = true,
  num? need,
  String dest = 'OpenSeaMap Baltic',
  String? replaces,
}) => PackCheckDto(
  length: mb(download),
  unpackedBytes: mb(unpacked),
  freeBytes: mb(free),
  needBytes: mb(need ?? (download + unpacked + 200)),
  fits: fits,
  destName: dest,
  replaces: replaces,
);

/// Every colour of a rendered text, icon and Material under [root] must be
/// a red-on-black one, never white.
void expectNoWhite(WidgetTester tester, Finder root) {
  const white = Color(0xFFFFFFFF);
  void ok(Color? c, String what) {
    if (c == null) return;
    expect(c, isNot(white), reason: what);
    if (c.a == 0) return;
    expect(c.r, greaterThanOrEqualTo(c.g), reason: what);
    expect(c.r, greaterThanOrEqualTo(c.b), reason: what);
  }

  final texts = tester.widgetList<RichText>(
    find.descendant(of: root, matching: find.byType(RichText)),
  );
  expect(texts, isNotEmpty);
  for (final t in texts) {
    ok(t.text.style?.color, 'text "${t.text.toPlainText()}"');
  }
  for (final e
      in find.descendant(of: root, matching: find.byType(Icon)).evaluate()) {
    final icon = e.widget as Icon;
    ok(icon.color ?? IconTheme.of(e).color, 'icon ${icon.icon}');
  }
  for (final e
      in find
          .descendant(of: root, matching: find.byType(Material))
          .evaluate()) {
    ok((e.widget as Material).color, 'material');
  }
  for (final e
      in find
          .descendant(of: root, matching: find.byType(DecoratedBox))
          .evaluate()) {
    final d = (e.widget as DecoratedBox).decoration;
    if (d is BoxDecoration) {
      ok(d.color, 'box');
      final b = d.border;
      if (b is Border) ok(b.top.color, 'border');
    }
  }
}

/// The size variants every screen is tested in: Compact and Comfortable,
/// each as the Android default and as Linux.
const densities = [UiDensity.comfortable, UiDensity.compact];

void linuxIf(bool linux) {
  if (!linux) return;
  debugDefaultTargetPlatformOverride = TargetPlatform.linux;
  addTearDown(() => debugDefaultTargetPlatformOverride = null);
}
