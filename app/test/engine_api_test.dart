// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/draw_list.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_engine_api.dart';

ChartGroupDto group(String id, String name, [List<String> paths = const []]) =>
    ChartGroupDto(
      id: id,
      name: name,
      elements: [for (final p in paths) GroupElementDto(path: p, excluded: [])],
    );

ChartInfoDto chart(String path, double s, double w, double n, double e) =>
    ChartInfoDto(
      path: path,
      name: path,
      kind: ChartKindDto.bsb,
      south: s,
      west: w,
      north: n,
      east: e,
      scale: 50000,
    );

void main() {
  late FakeEngineApi api;
  late List<EngineEventKind> kinds;

  setUp(() {
    api = FakeEngineApi();
    kinds = [];
    api.events().listen((e) => kinds.add(e.kind));
  });
  tearDown(() => api.close());

  void expectInvalid(void Function() f) => expect(
    f,
    throwsA(
      isA<BridgeError>().having(
        (e) => e.kind,
        'kind',
        BridgeErrorKind.invalidInput,
      ),
    ),
  );

  test('fake_matches_rules: delete active falls back to all charts', () async {
    api.saveChartGroup(group('a', 'Coast'));
    api.setActiveChartGroup('a');
    expect(api.activeChartGroup(), 'a');
    api.deleteChartGroup('a');
    expect(api.activeChartGroup(), isNull);
    expect(api.listChartGroups(), isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [
      EngineEventKind.chartsChanged,
      EngineEventKind.chartsChanged,
    ]);
  });

  test('fake_matches_rules: names are checked', () {
    api.saveChartGroup(group('a', 'Coast'));
    expectInvalid(() => api.saveChartGroup(group('b', '  coast ')));
    expectInvalid(() => api.saveChartGroup(group('b', '   ')));
    api.saveChartGroup(group('a', ' COAST ')); // same id may keep its name
    expect(api.listChartGroups().single.name, 'COAST');
  });

  test('fake_matches_rules: detail range and events', () async {
    expect(api.chartDetail(), 0);
    expectInvalid(() => api.setChartDetail(6));
    expectInvalid(() => api.setChartDetail(-6));
    api.setChartDetail(-5);
    api.setChartDetail(5);
    expect(api.chartDetail(), 5);
    await Future<void>.delayed(Duration.zero);
    expect(kinds.length, 2);
  });

  test('fake_matches_rules: active group, hidden, covers', () async {
    expectInvalid(() => api.setActiveChartGroup('nope'));
    api.setActiveChartGroup(null);
    expect(api.groupCovers('nope', 10, 10), isFalse);
    api.chartList = [chart('/c/a.kap', 0, 0, 20, 20)];
    api.saveChartGroup(group('g', 'G', ['/c/']));
    expect(api.groupCovers('g', 10, 10), isTrue);
    expect(api.groupCovers(null, 10, 10), isTrue);
    expect(api.groupCovers('g', 30, 10), isFalse);
    api.setChartHidden('/c/./a.kap', true);
    expect(api.hiddenCharts(), ['/c/a.kap']);
    expect(api.groupCovers('g', 10, 10), isFalse);
    api.setChartHidden('/c/a.kap', false);
    expect(api.hiddenCharts(), isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [
      EngineEventKind.chartsChanged, // set active null
      EngineEventKind.chartsChanged, // hide
      EngineEventKind.chartsChanged, // show
    ]);
  });

  test('fake_matches_rules: covers skips out-of-group and excluded', () {
    api.chartList = [
      chart('/c/in/a.kap', 0, 0, 20, 20),
      chart('/c/out/b.kap', 0, 0, 20, 20),
    ];
    api.saveChartGroup(group('g', 'G', ['/c/in']));
    expect(api.groupCovers('g', 10, 10), isTrue);
    api.saveChartGroup(
      ChartGroupDto(
        id: 'g',
        name: 'G',
        elements: [
          GroupElementDto(path: '/c/in', excluded: ['/c/in/a.kap']),
        ],
      ),
    );
    expect(api.groupCovers('g', 10, 10), isFalse);
    expect(api.groupCovers(null, 10, 10), isTrue);
  });

  test('fake_matches_rules: saving the active group emits', () async {
    api.saveChartGroup(group('a', 'A'));
    api.saveChartGroup(group('b', 'B'));
    api.setActiveChartGroup('a');
    await Future<void>.delayed(Duration.zero);
    kinds.clear();
    api.saveChartGroup(group('b', 'B2')); // not active: silent
    await Future<void>.delayed(Duration.zero);
    expect(kinds, isEmpty);
    api.saveChartGroup(group('a', 'A2'));
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [EngineEventKind.chartsChanged]);
  });

  // BridgeEngineApi.setChartDetail (range check before the i8 bridge call)
  // has no test here: BridgeEngineApi needs a DhruvaEngine, which needs the
  // native library that unit tests cannot load.

  test('fake vector tile is the draw list fixture', () async {
    final ppm = logicalPxPerMm();
    final bytes = await api.vectorTile(16, 19300, 24630, ppm);
    expect(bytes, File('test/fixtures/draw_list_sample.bin').readAsBytesSync());
    expect(api.vectorTileRequests, [(16, 19300, 24630, ppm)]);
    api.vectorTileBytes = null;
    expect(await api.vectorTile(16, 0, 0, 1), isNull);
  });

  // R24: a cache miss builds on the bridge's worker thread, never on the
  // UI thread, so the call hands back a Future.
  test('vector tile is fetched asynchronously', () {
    final EngineApi engine = api;
    final Object pending = engine.vectorTile(16, 0, 0, 1);
    expect(pending, isA<Future<Uint8List?>>());
  });

  test('fake objects at a point: settable result, calls recorded', () async {
    final none = await api.objectsAt(40.07, -73.95, 17.5, 16, 6.3);
    expect(none.cell, isNull);
    expect(none.objects, isEmpty);
    const found = ObjectsAtDto(
      cell: CellSummaryDto(
        name: 'DH5TEST1',
        edition: 7,
        update: 2,
        issueDate: '20270102',
        scale: 22000,
      ),
      objects: [
        ChartObjectDto(
          classAcronym: 'BOYLAT',
          className: 'Buoy, lateral',
          prim: 'point',
          attributes: [
            ObjectAttributeDto(acronym: 'COLOUR', name: 'Colour', value: 'red'),
          ],
        ),
      ],
    );
    api.objectsAtResult = found;
    final EngineApi engine = api;
    expect(await engine.objectsAt(40, -74, 12, 20, 4), same(found));
    expect(api.objectsAtRequests, [
      (40.07, -73.95, 17.5, 16.0, 6.3),
      (40.0, -74.0, 12.0, 20.0, 4.0),
    ]);
  });

  test('fake_matches_rules: S-52 settings checked, saved, announced', () async {
    S52SettingsDto s(double shallow, double safety, double deep) =>
        S52SettingsDto(
          shallowM: shallow,
          safetyM: safety,
          deepM: deep,
          category: DisplayCategoryDto.standard,
          text: true,
        );
    expect(api.s52Settings(), s(2, 3, 6));
    for (final bad in [
      s(4, 3, 6),
      s(2, 7, 6),
      s(-1, 3, 6),
      s(double.nan, 3, 6),
      s(2, 3, double.infinity),
      s(2, 3, 1000.5),
    ]) {
      expectInvalid(() => api.setS52Settings(bad));
    }
    await Future<void>.delayed(Duration.zero);
    expect(kinds, isEmpty);
    api.setS52Settings(s(2, 10, 12));
    expect(api.s52Settings(), s(2, 10, 12));
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [EngineEventKind.chartsChanged]);
  });

  test(
    'fake mob: markMob returns an active state and emits a mob event',
    () async {
      final got = <EngineEventDto>[];
      api.events().listen(got.add);
      expect(api.mobState().active, isFalse);
      final s = api.markMob();
      expect(s.active, isTrue);
      expect(s.marks, hasLength(1));
      expect(s.sounding, isTrue);
      expect(s.causes.single.kind, MobCauseKind.press);
      expect(api.mobState(), s);
      expect(api.mobCalls, ['markMob']);
      await Future<void>.delayed(Duration.zero);
      final ev = got.singleWhere((e) => e.kind == EngineEventKind.mob);
      expect(ev.mob, s);
    },
  );

  test('fake mob: silence, target, move and clear', () async {
    final s = api.markMob();
    api.silenceMob();
    expect(api.mobState().sounding, isFalse);
    expect(api.mobState().causes.every((c) => c.acknowledged), isTrue);
    final id = s.marks.single.id;
    api.setMobTarget(id);
    expect(api.mobState().targetId, id);
    api.moveMobMark(id, const LatLonDto(lat: 1, lon: 2));
    expect(api.mobState().marks.single.pos, const LatLonDto(lat: 1, lon: 2));
    expect(() => api.setMobTarget('nope'), throwsA(isA<BridgeError>()));
    final r = api.clearMob();
    expect(r.saved, 1);
    expect(api.mobState().active, isFalse);
    expect(api.mobCalls, contains('silenceMob'));
    expect(api.mobCalls.last, 'clearMob');
  });

  test('fake mob: clearMobError makes clear fail and keeps the MOB', () {
    api.markMob();
    api.clearMobError = BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    expect(() => api.clearMob(), throwsA(isA<BridgeError>()));
    expect(api.mobState().active, isTrue);
  });

  test('fake mob: emitMob sets the state and sends an event', () async {
    final got = <EngineEventDto>[];
    api.events().listen(got.add);
    const s = MobStateDto(
      active: true,
      marks: [],
      causes: [],
      sounding: true,
      elapsedS: 3,
      tickSeq: 5,
      restored: true,
      simulatorNote: false,
    );
    api.emitMob(s);
    expect(api.mobState(), s);
    await Future<void>.delayed(Duration.zero);
    expect(got.single.kind, EngineEventKind.mob);
    expect(got.single.mob, s);
  });

  test('new ids differ', () {
    expect(api.newChartGroupId(), isNot(api.newChartGroupId()));
  });
}
