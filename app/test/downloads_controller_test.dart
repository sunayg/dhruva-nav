// SPDX-License-Identifier: GPL-3.0-or-later

// The list behind Get charts: areas, search, the date line and the words
// for a source.

import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_map/flutter_map.dart' show LatLngBounds;
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';

import 'fakes/download_fixtures.dart';

ChartRegion region(String name, PackBoxDto? at, {num size = 10}) => ChartRegion(
  key: name,
  title: name,
  forms: [
    ChartForm(
      source('s', 'S', SourceFormatDto.kap, const []),
      pack(name, name, size: size, bbox: at),
    ),
  ],
);

void main() {
  test('one row per region, KAP first', () {
    final r = regionsOf(fixtureSources());
    expect(r.regions.map((e) => e.title), [
      'Baltic',
      'North Sea',
      'Europa1',
      'Adria',
      'Fiji',
      'California',
    ]);
    expect(r.unavailable.single.id, 'open-waters');
    expect(r.regions.first.forms.map((f) => f.label), ['KAP', 'MBTiles']);
    expect(r.regions.first.bytes, mb(815));
  });

  test('the area is in square degrees, across 180 too', () {
    expect(region('a', box(10, 50, 20, 55)).areaSqDeg, 50);
    expect(region('fiji', box(170, -20, -170, -10)).areaSqDeg, 200);
    expect(region('world', null).areaSqDeg, double.infinity);
    expect(biggerAreaSqDeg, 100);
  });

  test('the smallest area comes first, not the smallest download', () {
    final all = [
      region('wide', box(0, 0, 40, 40), size: 1),
      region('near', box(9, 9, 11, 11), size: 900),
      region('none', null),
    ];
    expect(regionsAt(all, const LatLng(10, 10)).map((r) => r.title), [
      'near',
      'wide',
    ]);
  });

  test('what is in view, smallest first, across 180 too', () {
    final all = [
      region('wide', box(150, -30, -150, 0)),
      region('fiji', box(170, -20, -170, -10)),
      region('east', box(-179, -16, -178, -15)),
      region('west', box(172, -16, 174, -15)),
      region('far', box(0, 0, 1, 1)),
      region('none', null),
    ];
    // As the map gives a view over the date line: edges cut at 180°.
    final over = LatLngBounds.worldSafe(
      north: -10,
      south: -20,
      longitudeCenter: 178,
      longitudeWidth: 14,
    );
    expect(regionsIn(all, over).map((r) => r.title), [
      'east',
      'west',
      'fiji',
      'wide',
    ]);
    final near = LatLngBounds.unsafe(
      north: -10,
      south: -20,
      east: -171,
      west: -180,
    );
    expect(regionsIn(all, near).map((r) => r.title), ['east', 'fiji', 'wide']);
  });

  test('only a box as wide as the world is the whole world', () {
    expect(region('w', box(-180, -90, 180, 90)).isWorld, isTrue);
    expect(region('sea', box(22.5, -41, 90, 41)).isWorld, isFalse);
    expect(region('fiji', box(170, -20, -170, -10)).isWorld, isFalse);
    expect(region('none', null).isWorld, isFalse);
  });

  test('a box across 180 holds both sides of it', () {
    final fiji = box(170, -20, -170, -10);
    expect(boxContains(fiji, const LatLng(-15, 179.5)), isTrue);
    expect(boxContains(fiji, const LatLng(-15, -179.5)), isTrue);
    expect(boxContains(fiji, const LatLng(-15, 0)), isFalse);
    expect(boxContains(fiji, const LatLng(-25, 179.5)), isFalse);
    // One outline, cut at 180 where the map ends: the halves meet there.
    final parts = crossingParts(fiji);
    expect(parts[0].first, const LatLng(-10, 180));
    expect(parts[0].last, const LatLng(-20, 180));
    expect(parts[1].first, const LatLng(-10, -180));
    expect(parts[1].last, const LatLng(-20, -180));
  });

  test('search: earlier in the name first, then the smaller area', () {
    final all = [
      region('West Island', box(0, 0, 1, 1)),
      region('Island Sea', box(0, 0, 30, 30)),
      region('Island Bay', box(0, 0, 2, 2)),
      region('Baltic', null),
    ];
    expect(searchRegions(all, ' iSLand ').map((r) => r.title), [
      'Island Bay',
      'Island Sea',
      'West Island',
    ]);
    expect(searchRegions(all, 'atlantis'), isEmpty);
  });

  test('who the charts are from', () {
    SourceDto from(
      String publisher, {
      bool official = true,
      bool plan = false,
    }) => source(
      's',
      'S',
      SourceFormatDto.s57,
      const [],
      publisher: publisher,
      official: official,
      planningOnly: plan,
    );
    expect(sourceLine(from('NOAA Office of Coast Survey')), 'Official, NOAA');
    expect(
      sourceLine(from('Hydrographic Office')),
      'Official, Hydrographic Office',
    );
    expect(sourceLine(from('OpenSeaMap', official: false)), 'OpenSeaMap');
    expect(
      sourceLine(from('SOEST', official: false, plan: true)),
      'SOEST · for planning only',
    );
  });

  test('a job finds its region, or none', () {
    final all = regionsOf(fixtureSources()).regions;
    DownloadJobDto job(String packId) => DownloadJobDto(
      id: 'a',
      sourceId: 'osm-mbtiles',
      packId: packId,
      name: 'x',
      phase: JobPhaseDto.queued,
      doneBytes: BigInt.zero,
      totalBytes: BigInt.zero,
      isUpdate: false,
      onlyUnpackLeft: false,
      keptAfterCancel: false,
      waitingForScan: false,
    );
    expect(regionOfJob(all, job('baltic-mbtiles'))!.title, 'Baltic');
    expect(regionOfJob(all, job('gone')), isNull);
  });

  test('charts_box_covers_the_pack_folder', () {
    ChartInfoDto c(String path, double w, double s, double e, double n) =>
        ChartInfoDto(
          path: path,
          name: path,
          kind: ChartKindDto.enc,
          west: w,
          south: s,
          east: e,
          north: n,
          scale: 50000,
        );
    final charts = [
      c('/c/NOAA California/a.000', -124, 33, -120, 36),
      c('/c/NOAA California/b/b.000', -122, 35, -117, 41),
      // Same start, other folder: not in the pack.
      c('/c/NOAA California North/x.000', -130, 45, -128, 48),
    ];
    final b = chartsBox(charts, '/c/NOAA California')!;
    expect(
      (b.westDeg, b.southDeg, b.eastDeg, b.northDeg),
      (-124.0, 33.0, -117.0, 41.0),
    );
    expect(chartsBox(charts, '/c/Elsewhere'), isNull);
  });
}
