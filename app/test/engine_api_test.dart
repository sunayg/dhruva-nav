// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/vector/draw_list.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    as frb;
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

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

  Future<void> expectInvalid(Future<void> Function() f) => expectLater(
    f(),
    throwsA(
      isA<BridgeError>().having(
        (e) => e.kind,
        'kind',
        BridgeErrorKind.invalidInput,
      ),
    ),
  );

  test('fake_matches_rules: delete active falls back to all charts', () async {
    await api.saveChartGroup(group('a', 'Coast'));
    await api.setActiveChartGroup('a');
    expect(api.activeChartGroup(), 'a');
    await api.deleteChartGroup('a');
    expect(api.activeChartGroup(), isNull);
    expect(await api.listChartGroups(), isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [
      EngineEventKind.chartsChanged,
      EngineEventKind.chartsChanged,
    ]);
  });

  test('fake_matches_rules: names are checked', () async {
    await api.saveChartGroup(group('a', 'Coast'));
    await expectInvalid(() => api.saveChartGroup(group('b', '  coast ')));
    await expectInvalid(() => api.saveChartGroup(group('b', '   ')));
    await api.saveChartGroup(
      group('a', ' COAST '),
    ); // same id may keep its name
    expect((await api.listChartGroups()).single.name, 'COAST');
  });

  test('fake_matches_rules: detail range and events', () async {
    expect(api.chartDetail(), 0);
    await expectInvalid(() => api.setChartDetail(6));
    await expectInvalid(() => api.setChartDetail(-6));
    await api.setChartDetail(-5);
    await api.setChartDetail(5);
    expect(api.chartDetail(), 5);
    await Future<void>.delayed(Duration.zero);
    expect(kinds.length, 2);
  });

  test('fake_matches_rules: active group, hidden, covers', () async {
    await expectInvalid(() => api.setActiveChartGroup('nope'));
    await api.setActiveChartGroup(null);
    expect(await api.groupCovers('nope', 10, 10), isFalse);
    api.chartList = [chart('/c/a.kap', 0, 0, 20, 20)];
    await api.saveChartGroup(group('g', 'G', ['/c/']));
    expect(await api.groupCovers('g', 10, 10), isTrue);
    expect(await api.groupCovers(null, 10, 10), isTrue);
    expect(await api.groupCovers('g', 30, 10), isFalse);
    await api.setChartHidden('/c/./a.kap', true);
    expect(api.hiddenCharts(), ['/c/a.kap']);
    expect(await api.groupCovers('g', 10, 10), isFalse);
    await api.setChartHidden('/c/a.kap', false);
    expect(api.hiddenCharts(), isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [
      EngineEventKind.chartsChanged, // set active null
      EngineEventKind.chartsChanged, // hide
      EngineEventKind.chartsChanged, // show
    ]);
  });

  test('fake_matches_rules: covers skips out-of-group and excluded', () async {
    api.chartList = [
      chart('/c/in/a.kap', 0, 0, 20, 20),
      chart('/c/out/b.kap', 0, 0, 20, 20),
    ];
    await api.saveChartGroup(group('g', 'G', ['/c/in']));
    expect(await api.groupCovers('g', 10, 10), isTrue);
    await api.saveChartGroup(
      ChartGroupDto(
        id: 'g',
        name: 'G',
        elements: [
          GroupElementDto(path: '/c/in', excluded: ['/c/in/a.kap']),
        ],
      ),
    );
    expect(await api.groupCovers('g', 10, 10), isFalse);
    expect(await api.groupCovers(null, 10, 10), isTrue);
  });

  test('fake_matches_rules: saving the active group emits', () async {
    await api.saveChartGroup(group('a', 'A'));
    await api.saveChartGroup(group('b', 'B'));
    await api.setActiveChartGroup('a');
    await Future<void>.delayed(Duration.zero);
    kinds.clear();
    await api.saveChartGroup(group('b', 'B2')); // not active: silent
    await Future<void>.delayed(Duration.zero);
    expect(kinds, isEmpty);
    await api.saveChartGroup(group('a', 'A2'));
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [EngineEventKind.chartsChanged]);
  });

  // BridgeEngineApi.setChartDetail (range check before the i8 bridge call)
  // has no test here: BridgeEngineApi needs a DhruvaEngine, which needs the
  // native library that unit tests cannot load.

  test('motion and GPS request calls: fake keeps and returns them', () async {
    // BridgeEngineApi forwards these four one to one; it cannot be built
    // here (native library), so the fake is what the widgets see.
    expect(api.lastMotion(), const MotionDto());
    expect(api.gpsRequest().intervalMs, 1000);
    expect(api.gpsRequest().recording, isFalse);
    expect(api.gpsRequest().following, isFalse);
    expect(api.fixIntervalS(), isNull);

    api.motion = const MotionDto(sogKn: 4.5, cogDeg: 100, lastCogDeg: 100);
    api.fixInterval = 1.0;
    expect(api.lastMotion().sogKn, 4.5);
    expect(api.lastMotion().cogDeg, 100);
    expect(api.fixIntervalS(), 1.0);

    api.setAppVisible(false);
    api.setAppVisible(true);
    expect(api.visibleCalls, [false, true]);

    api.emitGpsRequest(
      const GpsRequestDto(intervalMs: 5000, recording: true, following: false),
    );
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [EngineEventKind.gpsRequest]);
    expect(api.gpsRequest().intervalMs, 5000);
    expect(api.gpsRequest().recording, isTrue);
  });

  test('emitFix can carry the shown motion', () async {
    final events = <EngineEventDto>[];
    api.events().listen(events.add);
    api.emitFix(
      PositionFixDto(
        pos: const LatLonDto(lat: 50, lon: 0),
        sogKn: 5,
        cogDeg: 80,
        timeMs: 1,
        source: FixSourceDto.device,
      ),
      shown: const MotionDto(sogKn: 4.5, cogDeg: 100, lastCogDeg: 100),
    );
    await Future<void>.delayed(Duration.zero);
    expect(events.single.shown?.cogDeg, 100);
  });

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
  test('vector tile is fetched asynchronously', () async {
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

  test('fake CM93: offsets recorded, outline moved, areas returned', () async {
    final EngineApi engine = api;
    expect(api.cm93OffsetCalls, isEmpty);
    await engine.setCm93Offset('k', 30, 0);
    expect(api.cm93OffsetCalls, [('k', 30.0, 0.0)]);

    final flat = await engine.cm93AreaOutline('k', 0, 0);
    final moved = await engine.cm93AreaOutline('k', 30, 0);
    expect(flat, isNotNull);
    expect(moved, isNotNull);
    expect(moved!.length, flat!.length);
    expect(moved.first.lon, greaterThan(flat.first.lon));
    expect(moved.first.lat, flat.first.lat);
    expect(api.cm93OutlineCalls, [('k', 0.0, 0.0), ('k', 30.0, 0.0)]);

    const area = Cm93AreaDto(
      key: 'set|1',
      label: 'D 1234',
      scale: 100000,
      year: 2015,
      eastM: 5,
      northM: -2,
      wgsEastM: 1.5,
    );
    api.objectsAtResult = const ObjectsAtDto(
      objects: [
        ChartObjectDto(
          classAcronym: 'DEPARE',
          className: 'Depth area',
          prim: 'area',
          attributes: [],
          areaIndex: 0,
        ),
      ],
      areas: [area],
    );
    final found = await engine.objectsAt(40, -74, 12, 20, 4);
    expect(found.areas.single, area);
    expect(found.objects.single.areaIndex, 0);
    expect(area.wgsNorthM, isNull);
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
      await expectInvalid(() => api.setS52Settings(bad));
    }
    await Future<void>.delayed(Duration.zero);
    expect(kinds, isEmpty);
    await api.setS52Settings(s(2, 10, 12));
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
    final r = await api.clearMob(0);
    expect(r.saved, 1);
    expect(api.mobState().active, isFalse);
    expect(api.mobCalls, contains('silenceMob'));
    expect(api.mobCalls.last, 'clearMob');
  });

  test('fake mob: clearMobError makes clear fail and keeps the MOB', () async {
    api.markMob();
    api.clearMobError = BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await expectLater(api.clearMob(0), throwsA(isA<BridgeError>()));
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

  test('new ids differ', () async {
    expect(api.newChartGroupId(), isNot(api.newChartGroupId()));
  });

  // Tides. (`group` is the chart-group helper above.)
  {
    const info = TideStationInfoDto(
      id: 'builtin:xtide#7',
      name: 'Test station',
      kind: TideStationKindDto.tide,
      isReference: true,
      lat: 37.8,
      lon: -122.4,
      zone: 'America/Los_Angeles',
      zoneKnown: true,
      sourceName: 'XTide',
      dataSource: 'NOAA via XTide',
    );

    test(
      'tides: the fake records added files and returns what is set',
      () async {
        api.tideSourceList = [
          const TideSourceDto(
            key: 'builtin:xtide',
            name: 'XTide',
            builtin: true,
            enabled: true,
            loading: false,
            stations: 3,
            warnings: [],
          ),
        ];
        expect(api.tideSources().single.key, 'builtin:xtide');
        await api.addTideFiles(['/a/b.tcd', '/c/d.idx']);
        expect(api.addedTideFiles, [
          ['/a/b.tcd', '/c/d.idx'],
        ]);
        api.removeTideSource('x');
        api.moveTideSource('y', true);
        api.setBuiltinTidesEnabled('builtin:ticon', false);
        expect(api.tideCalls, [
          'remove x',
          'move y up',
          'builtin builtin:ticon off',
        ]);
      },
    );

    test('tides: predictions and station lists come from the fake', () async {
      final state = TideStationStateDto(
        info: info,
        value: 1.2,
        rising: true,
        levelFraction: 0.5,
        slack: false,
      );
      api.tideStates = [state];
      final got = await api.tideStationsIn(37, -123, 38, -122, 1000, 300);
      expect(got.single.info.id, 'builtin:xtide#7');
      expect(api.tideStationQueries.single, (
        37.0,
        -123.0,
        38.0,
        -122.0,
        1000,
        300,
      ));

      api.tidePredictionResult = TidePredictionDto(
        info: info,
        pointsMs: frb.Int64List.fromList([0, 600000]),
        values: Float64List.fromList([1.0, 1.5]),
        events: const [],
        stationOffsetS: -28800,
      );
      final p = await api.tidePrediction('builtin:xtide#7', 0, 600000);
      expect(p.pointsMs.inner, [0, 600000]);
      expect(p.distanceNm, isNull);
      expect(api.tidePredictionQueries.single, ('builtin:xtide#7', 0, 600000));
    });

    test('tides: prediction errors keep the engine text', () async {
      api.tidePredictionError = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'No prediction for 2200 in this data',
      );
      expect(
        api.tidePrediction('builtin:xtide#7', 0, 1),
        throwsA(
          isA<BridgeError>().having(
            (e) => e.message,
            'message',
            'No prediction for 2200 in this data',
          ),
        ),
      );
    });

    test('tides: a station day is a pair of UTC times', () async {
      api.tideDay = const TideDayDto(startMs: 100, endMs: 90000100);
      final d = api.tideStationDay('builtin:xtide#7', 2026, 12, 20);
      expect(d.endMs - d.startMs, 90000000);
      expect(api.tideCalls.last, 'day builtin:xtide#7 2026-12-20');
    });

    test('tides: TidesChanged is its own event kind', () async {
      api.emit(const EngineEventDto(kind: EngineEventKind.tidesChanged));
      await Future<void>.delayed(Duration.zero);
      expect(kinds, [EngineEventKind.tidesChanged]);
    });
  }

  // A test file helper named `group` hides flutter_test's, so these are
  // plain tests that call `seed()` first.
  ChartInfoDto kap(String path) => chart(path, 0, 0, 20, 20);

  void seed() {
    api.chartList = [
      kap('/c/KAP/a.kap'),
      kap('/c/MBTiles/b.mbtiles'),
      kap('/c/own.kap'),
    ];
    api.autoGroups = [
      group('auto:/c', 'c', ['/c']),
      group('auto:/c/KAP', 'KAP', ['/c/KAP']),
      group('auto:/c/MBTiles', 'MBTiles', ['/c/MBTiles']),
    ];
  }

  test('auto groups and Charts here come from the fixture folders', () async {
    seed();
    expect(api.listAutoChartGroups().length, 3);
    api.chartsHereList = [
      ChartHereDto(
        info: kap('/c/KAP/a.kap'),
        state: ChartHereStateDto.on_,
        folder: '/c/KAP',
        folderName: 'KAP',
        folderTotal: 1,
        onTop: false,
      ),
    ];
    expect(api.chartsHere(10, 10, 5, 5, 15, 15, 8), isNotEmpty);
    expect(api.calls, contains('chartsHere 8'));
  });

  test('auto switch: off empties the list and drops an active auto', () async {
    seed();
    expect(api.autoChartGroupsOn(), isTrue);
    await api.setActiveChartGroup('auto:/c/KAP');
    expect(api.activeChartGroup(), 'auto:/c/KAP');
    await api.setAutoChartGroupsOn(false);
    expect(api.autoChartGroupsOn(), isFalse);
    expect(api.listAutoChartGroups(), isEmpty);
    expect(api.activeChartGroup(), isNull);
    await expectInvalid(() => api.setActiveChartGroup('auto:/c/KAP'));
  });

  test(
    'copy of an auto group is hand-made; an unknown id is invalid',
    () async {
      seed();
      final copy = await api.copyAutoChartGroup('auto:/c/KAP');
      expect(copy.id, isNot(startsWith('auto:')));
      expect(copy.name, 'KAP');
      expect((await api.listChartGroups()).single.id, copy.id);
      expect((await api.copyAutoChartGroup('auto:/c/KAP')).name, 'KAP 2');
      await expectInvalid(() => api.copyAutoChartGroup('auto:/nope'));
    },
  );

  test('a notice is taken once', () async {
    seed();
    api.notice = const GroupNoticeDto(kind: GroupNoticeKind.gone, name: 'KAP');
    expect(api.takeGroupNotice()?.name, 'KAP');
    expect(api.takeGroupNotice(), isNull);
  });

  test('charts under, and the old settings\' notices, once each', () async {
    api.chartsUnderMap = {'/c/a.kap': '/d'};
    expect(await api.chartsUnder(0, 0, 0, 0, 1, 1, 9), {'/c/a.kap': '/d'});
    expect(api.chartsUnderRequests, [9]);
    api.chartNotices.addAll([
      ChartNoticeDto.orderCleared,
      ChartNoticeDto.groupCleared,
    ]);
    expect(api.takeChartNotice(), ChartNoticeDto.orderCleared);
    expect(api.takeChartNotice(), ChartNoticeDto.groupCleared);
    expect(api.takeChartNotice(), isNull);
  });

  test('switches: charts and folders on and off, folder names', () async {
    seed();
    expect(api.anyChartSwitched(), isFalse);
    await api.setChartOn('/c/KAP/a.kap', false);
    expect(api.switchedOff, {'/c/KAP/a.kap'});
    expect(api.anyChartSwitched(), isTrue);
    await api.setChartOn('/c/KAP/a.kap', true);
    expect(api.anyChartSwitched(), isFalse);
    await api.setFolderOn('/c', false);
    expect(api.switchedOff, {'/c/own.kap'});
    await api.setFolderOn('/c', true);
    expect(api.switchedOff, isEmpty);
    expect(api.anyChartSwitched(), isFalse);
    expect(api.chartFolderName('/c/KAP/'), 'KAP');
    await api.renameChartFolder('/c/KAP', ' Harbour ');
    expect(api.folderNames, {'/c/KAP': 'Harbour'});
    expect(api.chartFolderName('/c/KAP/'), 'Harbour');
    await api.renameChartFolder('/c/KAP', '');
    expect(api.folderNames, isEmpty);
    expect(api.chartFolderName('/c/KAP'), 'KAP');
    await Future<void>.delayed(Duration.zero);
    expect(kinds, isNotEmpty);
    expect(kinds, everyElement(EngineEventKind.chartsChanged));
  });

  test('overlay tiles: null unless bytes are set', () async {
    seed();
    expect(api.overlayPacksOn(), isFalse);
    expect(await api.renderOverlayTile(1, 0, 0, ColourModeDto.day), isNull);
    api.overlayPacksOnValue = true;
    api.overlayTileBytes = FakeEngineApi.tilePng;
    expect(api.overlayPacksOn(), isTrue);
    expect(
      (await api.renderOverlayTile(1, 0, 0, ColourModeDto.night))?.png,
      FakeEngineApi.tilePng,
    );
    expect(api.overlayTileRequests, [
      (1, 0, 0, ColourModeDto.day),
      (1, 0, 0, ColourModeDto.night),
    ]);
  });

  PluginManifestDto manifest({List<String> hosts = const []}) =>
      PluginManifestDto(
        id: 'org.example.rings',
        name: 'Rings',
        version: '1.0.0',
        api: '0.2.0',
        author: 'Someone',
        licence: 'MIT',
        description: 'Range rings',
        permissions: const [
          PluginPermissionDto(
            permission: PermissionDto.position,
            reason: 'Centre the rings on the boat',
            granted: false,
          ),
        ],
        hosts: hosts,
        memoryBytes: 128 << 20,
        storageBytes: 64 << 20,
      );

  Future<void> expectKind(BridgeErrorKind kind, Future<void> Function() f) =>
      expectLater(
        f(),
        throwsA(isA<BridgeError>().having((e) => e.kind, 'kind', kind)),
      );

  InstallOfferDto offer({
    TrustDto trust = TrustDto.newPlugin,
    int token = 42,
  }) => InstallOfferDto(
    token: token,
    manifest: manifest(),
    signed: true,
    keyFingerprint: 'aaaa bbbb cccc dddd eeee ffff 0000 1111',
    trust: trust,
    newPermissions: const [PermissionDto.position],
    newHosts: const [],
    positionAndNetwork: false,
  );

  test('plugins: plugin calls round-trip through the fake', () async {
    final seen = <EngineEventDto>[];
    final sub = api.events().listen(seen.add);
    addTearDown(sub.cancel);

    // Install: inspect, then install and turn on.
    expect(await api.plugins(), isEmpty);
    api.nextOffer = offer();
    final o = await api.pluginInspect(Uint8List.fromList([1, 2, 3]));
    expect(o.manifest.id, 'org.example.rings');
    expect(api.inspected.single, [1, 2, 3]);
    await api.pluginInstall(o.token, turnOn: true);
    final list = await api.plugins();
    expect(list.single.id, 'org.example.rings');
    expect(list.single.state, PluginStateDto.running);
    expect(list.single.permissions.single.granted, isTrue);
    expect(api.pluginsOffReason(), isNull);

    // Switches and rows.
    await api.pluginSetOn('org.example.rings', false);
    expect((await api.plugins()).single.state, PluginStateDto.off);
    await api.pluginSetOn('org.example.rings', true);
    await api.pluginRevoke('org.example.rings', PermissionDto.position, true);
    expect((await api.plugins()).single.permissions.single.granted, isFalse);
    await api.pluginMuteNotices('org.example.rings', true);
    expect((await api.plugins()).single.noticesMuted, isTrue);
    await api.pluginsSetMaster(false);
    await api.pluginsSetInternet(true);
    expect(api.masterOn, isFalse);
    expect(api.internetOn, isTrue);
    expect(await api.pluginsMasterOn(), isFalse);
    expect(await api.pluginsInternetOn(), isTrue);

    // Settings.
    api.settingsSchemas['org.example.rings'] = '{"type":"object"}';
    expect(api.pluginSettingsSchema('org.example.rings'), isNotNull);
    expect(api.pluginSettingsSchema('nope'), isNull);
    expect(await api.pluginSettings('org.example.rings'), '{}');
    await api.pluginSetSettings('org.example.rings', '{"step":2}');
    expect(await api.pluginSettings('org.example.rings'), '{"step":2}');
    await expectKind(
      BridgeErrorKind.notFound,
      () => api.pluginSetSettings('nope', '{}'),
    );

    // Panels and actions.
    api.panels[('org.example.rings', 'main')] = const UiNodeDto(
      id: 'root',
      kind: UiKindDto.column,
      children: [],
      facts: [],
      columns: [],
      rows: [],
      options: [],
      cells: [],
      hints: [],
      pickRows: [],
    );
    expect(api.pluginPanel('org.example.rings', 'main')?.id, 'root');
    expect(api.pluginPanel('org.example.rings', 'other'), isNull);
    const press = UiActionDto(kind: UiActionKind.press);
    await api.pluginUi('org.example.rings', 'main', 'go', press);
    expect(api.uiActions.single.node, 'go');
    await expectKind(
      BridgeErrorKind.notFound,
      () => api.pluginUi('nope', 'main', 'go', press),
    );

    // Layers: the row, the tile, the palette.
    api.pluginLayerList = const [
      PluginLayerInfoDto(
        plugin: 'org.example.rings',
        layer: 'ring',
        name: 'Rings',
        on_: false,
        opacity: 1,
        stopped: false,
        timed: false,
        timeState: 0,
      ),
    ];
    await api.setPluginLayer('org.example.rings', 'ring', true, 0.5);
    final row = (await api.pluginLayers()).single;
    expect((row.on_, row.opacity), (true, 0.5));
    await expectInvalid(
      () => api.setPluginLayer('org.example.rings', 'ring', true, 0.05),
    );
    await expectKind(
      BridgeErrorKind.notFound,
      () => api.setPluginLayer('org.example.rings', 'nope', true, 1),
    );
    expect(
      await api.pluginLayerTile('org.example.rings', 'ring', 3, 1, 2, 4),
      isNull,
    );
    api.pluginTileBytes = Uint8List.fromList([9]);
    expect(await api.pluginLayerTile('org.example.rings', 'ring', 3, 1, 2, 4), [
      9,
    ]);
    await expectInvalid(
      () => api.pluginLayerTile('org.example.rings', 'ring', 3, 8, 0, 4),
    );
    expect(api.pluginPalette(ColourModeDto.day), hasLength(64));
    api.pluginSetColourMode(ColourModeDto.night);
    expect(api.pluginColourMode, ColourModeDto.night);

    // Drafts need the hash the person saw.
    final hash = Uint8List.fromList(List.filled(32, 7));
    api.draftList = [
      DraftDto(
        id: 'd1',
        plugin: 'org.example.rings',
        sourceName: 'Rings',
        kind: DraftKindDto.marks,
        points: const [DraftPointDto(at: LatLonDto(lat: 1, lon: 2), name: 'A')],
        pointCount: 1,
        summary: '1 mark',
        createdMs: 0,
        hash: hash,
      ),
      DraftDto(
        id: 'd2',
        plugin: 'org.example.rings',
        sourceName: 'Rings',
        kind: DraftKindDto.route,
        name: 'R',
        points: const [],
        pointCount: 0,
        summary: 'A route',
        createdMs: 0,
        hash: hash,
      ),
    ];
    expect(api.drafts(), hasLength(2));
    await expectInvalid(() => api.approveDraft('d1', Uint8List(32)));
    await expectInvalid(() => api.approveDraft('d1', Uint8List(5)));
    expect(api.drafts(), hasLength(2));
    await api.approveDraft('d1', hash);
    expect(api.approvedDrafts, ['d1']);
    api.dismissDraft('d2');
    expect(api.drafts(), isEmpty);
    expect(
      () => api.dismissDraft('d2'),
      throwsA(
        isA<BridgeError>().having(
          (e) => e.kind,
          'kind',
          BridgeErrorKind.notFound,
        ),
      ),
    );

    // Small calls.
    await api.pluginFilePicked(7, '/x/a.gpx');
    await api.pluginFilePicked(8, null);
    expect(api.pickedFiles, [(7, '/x/a.gpx'), (8, null)]);
    api.pluginCancelJob('org.example.rings', 3);
    expect(api.cancelledJobs, [('org.example.rings', 3)]);
    api.setForeground(false);
    expect(api.foreground, isFalse);

    // Events: every change above came as a plugins event, never as a
    // charts event.
    await Future<void>.delayed(Duration.zero);
    expect(seen, isNotEmpty);
    expect(seen.map((e) => e.kind), everyElement(EngineEventKind.plugins));
    expect(
      seen.map((e) => e.plugin!.kind),
      containsAll([
        PluginEventKind.stateChanged,
        PluginEventKind.layerChanged,
        PluginEventKind.draftsChanged,
      ]),
    );

    // Removing it takes it away.
    await api.pluginRemove('org.example.rings');
    expect(await api.plugins(), isEmpty);
    await expectKind(
      BridgeErrorKind.notFound,
      () => api.pluginRemove('org.example.rings'),
    );
  });

  test('plugins: a different author installs only when accepted', () async {
    api.nextOffer = offer(trust: TrustDto.differentKey);
    final o = await api.pluginInspect(Uint8List(1));
    await expectInvalid(() => api.pluginInstall(o.token, turnOn: false));
    expect(await api.plugins(), isEmpty);
    // The offer was used up by the refusal: the person chooses the file
    // again, sees the warning, and accepts.
    final again = await api.pluginInspect(Uint8List(1));
    await api.pluginInstall(again.token, turnOn: false, acceptNewKey: true);
    expect((await api.plugins()).single.state, PluginStateDto.off);
  });

  test(
    'plugins: a downgrade never installs and an old token is refused',
    () async {
      api.nextOffer = offer(trust: TrustDto.downgrade);
      final o = await api.pluginInspect(Uint8List(1));
      await expectInvalid(
        () => api.pluginInstall(o.token, turnOn: false, acceptNewKey: true),
      );
      // An offer is used once.
      await expectInvalid(() => api.pluginInstall(999, turnOn: false));
    },
  );

  test('plugins: a bad package is a badFile error', () async {
    api.failInspect = true;
    await expectLater(
      api.pluginInspect(Uint8List(1)),
      throwsA(
        isA<BridgeError>().having(
          (e) => e.kind,
          'kind',
          BridgeErrorKind.badFile,
        ),
      ),
    );
  });

  test('plugins: plugin events carry what the app needs', () async {
    final got = <EngineEventDto>[];
    final sub = api.events().listen(got.add);
    addTearDown(sub.cancel);
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.pickFile,
        plugin: 'a.b',
        req: 5,
        title: 'Pick a file',
        extensions: ['gpx'],
        names: [],
      ),
    );
    await Future<void>.delayed(Duration.zero);
    expect(got.single.kind, EngineEventKind.plugins);
    expect(got.single.plugin!.req, 5);
    expect(got.single.plugin!.extensions, ['gpx']);
  });

  test('fake_records_download_calls', () async {
    DownloadJobDto job(JobPhaseDto phase, {PauseWhyDto? why}) => DownloadJobDto(
      id: 'job1',
      sourceId: 'openseamap',
      packId: 'fiji-kap',
      name: 'OpenSeaMap Fiji',
      phase: phase,
      pauseWhy: why,
      doneBytes: BigInt.from(10),
      totalBytes: BigInt.from(100),
      isUpdate: false,
      onlyUnpackLeft: false,
      keptAfterCancel: false,
      waitingForScan: false,
    );
    final pack = PackDto(
      id: 'fiji-kap',
      name: 'Fiji',
      bytes: BigInt.from(100),
      unpackedBytes: BigInt.from(300),
      bbox: const PackBoxDto(
        westDeg: 170,
        southDeg: -20,
        eastDeg: -170,
        northDeg: -10,
      ),
      bboxApprox: false,
      region: 'fiji',
    );
    api.sources = [
      SourceDto(
        id: 'openseamap',
        name: 'OpenSeaMap',
        publisher: 'OpenSeaMap',
        home: 'https://openseamap.org',
        format: SourceFormatDto.kap,
        official: false,
        planningOnly: true,
        licence: 'CC BY-SA 2.0',
        licenceUrl: 'https://example.org/licence',
        needsReader: false,
        packs: [pack],
      ),
    ];
    api.refreshResult = true;
    api.nextJobId = 'job1';

    expect((await api.chartSources()).single.packs.single.id, 'fiji-kap');
    expect(await api.refreshChartSources(), isTrue);
    expect((await api.checkPack('openseamap', 'fiji-kap')).fits, isTrue);
    expect(
      await api.downloadPack('openseamap', 'fiji-kap', metered: true),
      'job1',
    );
    await api.pauseDownload('job1');
    await api.resumeDownload('job1', metered: false);
    await api.cancelDownload('job1');
    await api.setMetered(true);
    expect(await api.installedPacks(), isEmpty);
    expect(await api.checkUpdates(), isEmpty);
    expect(api.downloadCalls, [
      'chartSources',
      'refreshChartSources',
      'checkPack openseamap fiji-kap',
      'downloadPack openseamap fiji-kap metered=true',
      'pauseDownload job1',
      'resumeDownload job1 metered=false',
      'cancelDownload job1',
      'setMetered true',
      'installedPacks',
      'checkUpdates',
    ]);
    expect(api.metered, isTrue);

    // A scripted error is thrown by that call only.
    api.downloadErrors['checkPack'] = const BridgeError(
      kind: BridgeErrorKind.noInternet,
      message: 'No internet connection.',
    );
    await expectLater(
      api.checkPack('openseamap', 'fiji-kap'),
      throwsA(
        isA<BridgeError>().having(
          (e) => e.kind,
          'kind',
          BridgeErrorKind.noInternet,
        ),
      ),
    );
    expect(await api.refreshChartSources(), isTrue);

    // emitDownload sends a Download event with the job and keeps
    // downloads() in step.
    final seen = <DownloadJobDto?>[];
    final sub = api.events().listen((e) {
      if (e.kind == EngineEventKind.download) seen.add(e.download);
    });
    api.emitDownload(job(JobPhaseDto.downloading));
    api.emitDownload(job(JobPhaseDto.paused, why: PauseWhyDto.metered));
    await Future<void>.delayed(Duration.zero);
    expect(seen.map((j) => j?.phase), [
      JobPhaseDto.downloading,
      JobPhaseDto.paused,
    ]);
    expect(seen.last?.pauseWhy, PauseWhyDto.metered);
    final listed = await api.downloads();
    expect(listed.single.phase, JobPhaseDto.paused);
    expect(kinds, contains(EngineEventKind.download));
    await sub.cancel();
  });

  test('chart folder order: set, bands and band tiles', () async {
    expect(api.chartBands().map((b) => b.vector), [false, true, false]);
    expect(api.chartFolderOrder(), isEmpty);
    await api.setChartFolderOrder(['/c/b', '/c/a']);
    expect(api.folderOrderCalls, [
      ['/c/b', '/c/a'],
    ]);
    expect(api.chartFolderOrder(), ['/c/b', '/c/a']);
    final tile = await api.renderBandTile(0, 3, 1, 2, ColourModeDto.day);
    expect(tile?.png, FakeEngineApi.tilePng);
    expect(tile?.complete, isTrue);
    final list = await api.vectorBandTile(1, 3, 1, 2, 3.0);
    expect(list, api.vectorTileBytes);
    expect(api.bandTileRequests, [(0, 3, 1, 2), (1, 3, 1, 2)]);
  });
}
