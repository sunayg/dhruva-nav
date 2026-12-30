// SPDX-License-Identifier: GPL-3.0-or-later

// The recording sign: the chip at the top left of the chart, and the path
// being recorded, drawn behind the boat.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/map/chart_screen.dart' show ChartScreen;
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tracks/live_track.dart';
import 'package:dhruva/tracks/tracks_screen.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

const _chip = Key('recordingChip');
const _line = Key('liveTrack');

class _Api extends FakeEngineApi {
  final reads = <int>[];

  /// Each [recordingPath] waits for the next gate here, if any.
  final gates = <Completer<void>>[];
  bool failStart = false;
  bool failRead = false;

  @override
  Future<List<TrackPointDto>> recordingPath(int max) async {
    reads.add(max);
    final now = await super.recordingPath(max);
    if (gates.isNotEmpty) await gates.removeAt(0).future;
    if (failRead) {
      throw const BridgeError(kind: BridgeErrorKind.store, message: 'busy');
    }
    return now;
  }

  @override
  Future<String> startTrack(String name) {
    if (failStart) {
      throw const BridgeError(kind: BridgeErrorKind.store, message: 'full');
    }
    return super.startTrack(name);
  }
}

/// About [m] metres north of 18.9, 72.83.
LatLonDto _at(double m) => LatLonDto(lat: 18.9 + m / 111195, lon: 72.83);

/// Recorded points at these places.
List<TrackPointDto> _path(List<LatLonDto> at) => [
  for (final p in at) TrackPointDto(pos: p),
];

PositionFixDto _fix(double m) => PositionFixDto(
  pos: _at(m),
  sogKn: 4,
  cogDeg: 0,
  timeMs: 1766000000000,
  source: FixSourceDto.device,
);

PluginJobDto _job() => const PluginJobDto(
  plugin: 'p',
  job: 1,
  state: PluginJobState.running,
  fraction: 0.5,
  text: 'Working',
  showed: false,
);

const _mob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'a',
      number: 1,
      pressedAtMs: 1,
      pos: LatLonDto(lat: 18.9, lon: 72.83),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'a',
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: true)],
  sounding: false,
  elapsedS: 5,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

void main() {
  late _Api api;

  setUp(() => api = _Api());
  tearDown(() => api.close());

  group('LiveTrack', () {
    List<double> lats(LiveTrack t) => [for (final p in t.points) p.lat];

    test('reads once for a new recording, then appends fixes', () async {
      api.recording = 'a';
      api.recordingPoints = _path([_at(0), _at(20)]);
      final t = LiveTrack(api);
      await t.sync('a');
      await t.sync('a');
      expect(api.reads, [2000]);
      t.onFix(_fix(25));
      expect(t.points, hasLength(2), reason: 'under 10 m from the last');
      t.onFix(_fix(35));
      expect(lats(t), [_at(0).lat, _at(20).lat, _at(35).lat]);
      expect(api.reads, hasLength(1));
    });

    test('keeps the newest 2000 points', () async {
      api.recording = 'a';
      api.recordingPoints = [
        for (var i = 0; i < 2000; i++) TrackPointDto(pos: _at(i * 20)),
      ];
      final t = LiveTrack(api);
      await t.sync('a');
      t.onFix(_fix(50000));
      expect(t.points, hasLength(2000));
      expect(t.points.first.lat, _at(20).lat);
      expect(t.points.last.lat, _at(50000).lat);
    });

    test('a fix the engine does not record is not drawn', () async {
      api.recording = 'a';
      final gate = Completer<void>();
      api.gates.add(gate);
      final t = LiveTrack(api);
      final read = t.sync('a');
      PositionFixDto poor(double m, double accuracyM) => PositionFixDto(
        pos: _at(m),
        accuracyM: accuracyM,
        timeMs: 1766000000000,
        source: FixSourceDto.device,
      );
      // During the read and after it.
      t.onFix(poor(1000, 101));
      t.onFix(_fix(0));
      gate.complete();
      await read;
      t.onFix(poor(2000, 500));
      t.onFix(poor(3000, double.nan));
      t.onFix(
        const PositionFixDto(
          pos: LatLonDto(lat: double.nan, lon: 72.83),
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        ),
      );
      t.onFix(poor(100, 100));
      expect(lats(t), [_at(0).lat, _at(100).lat]);
    });

    test('nothing recorded: no points, fixes ignored', () async {
      api.recording = 'a';
      api.recordingPoints = _path([_at(0), _at(20)]);
      final t = LiveTrack(api);
      await t.sync('a');
      await t.sync(null);
      t.onFix(_fix(100));
      expect(t.points, isEmpty);
    });

    test('a late read of the old track is dropped', () async {
      api.recording = 'a';
      api.recordingPoints = _path([_at(0), _at(20)]);
      final gate = Completer<void>();
      api.gates.add(gate);
      final t = LiveTrack(api);
      final old = t.sync('a');
      api.recording = 'b';
      api.recordingPoints = _path([_at(500)]);
      await t.sync('b');
      gate.complete();
      await old;
      expect(lats(t), [_at(500).lat]);
    });

    test('fixes during the read are kept after it', () async {
      api.recording = 'a';
      api.recordingPoints = _path([_at(0), _at(20)]);
      final gate = Completer<void>();
      api.gates.add(gate);
      final t = LiveTrack(api);
      final read = t.sync('a');
      t.onFix(_fix(60));
      gate.complete();
      await read;
      expect(lats(t), [_at(0).lat, _at(20).lat, _at(60).lat]);
    });

    test('a failed read still draws what comes next', () async {
      api.recording = 'a';
      api.failRead = true;
      final t = LiveTrack(api);
      await t.sync('a');
      t.onFix(_fix(0));
      t.onFix(_fix(20));
      expect(t.points, hasLength(2));
    });
  });

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 400));
  }

  Future<void> pumpApp(
    WidgetTester tester, {
    Size size = const Size(360, 640),
    UiSize ui = UiSize.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    ValueNotifier<GpsOff?>? gpsOff,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialSize: ui,
        initialMode: mode,
        gpsOff: gpsOff,
      ),
    );
    await settle(tester);
  }

  Future<void> fromMenu(WidgetTester tester, String key) async {
    final menu = find.byKey(const Key('menuButton'));
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    final item = find.byKey(Key(key));
    await tester.ensureVisible(item);
    await tester.pumpAndSettle();
    await tester.tap(item);
    await tester.pumpAndSettle();
  }

  List<double> drawn(WidgetTester tester) => [
    for (final p
        in tester
            .widget<PolylineLayer>(find.byKey(_line))
            .polylines
            .single
            .points)
      p.latitude,
  ];

  void recordingAlready() {
    api.recording = 'rec0';
    api.recordingPoints = _path([_at(0), _at(20)]);
    api.fix = _fix(20);
  }

  testWidgets('start shows the chip and the line, stop takes them away', (
    tester,
  ) async {
    await pumpApp(tester);
    expect(find.byKey(_chip), findsNothing);
    expect(find.byKey(_line), findsNothing);
    api.emitFix(_fix(0)); // Start track needs a position
    await settle(tester);
    await fromMenu(tester, 'menuTrack');
    expect(find.byKey(_chip), findsOneWidget);
    expect(
      find.descendant(of: find.byKey(_chip), matching: find.text('Recording')),
      findsOneWidget,
    );
    api.emitFix(_fix(0));
    api.emitFix(_fix(30));
    await settle(tester);
    expect(drawn(tester), [_at(0).lat, _at(30).lat]);
    await fromMenu(tester, 'menuTrack');
    expect(find.byKey(_chip), findsNothing);
    expect(find.byKey(_line), findsNothing);

    // Started again: a new line, nothing of the old one.
    await fromMenu(tester, 'menuTrack');
    api.emitFix(_fix(100));
    api.emitFix(_fix(130));
    await settle(tester);
    expect(drawn(tester), [_at(100).lat, _at(130).lat]);
  });

  testWidgets('a failed start shows nothing', (tester) async {
    api.failStart = true;
    await pumpApp(tester);
    await fromMenu(tester, 'menuTrack');
    expect(find.byKey(_chip), findsNothing);
    expect(find.byKey(_line), findsNothing);
  });

  testWidgets('there after a restart, with one read', (tester) async {
    recordingAlready();
    await pumpApp(tester);
    expect(find.byKey(_chip), findsOneWidget);
    expect(drawn(tester), [_at(0).lat, _at(20).lat]);
    api.emitFix(_fix(50));
    api.emitFix(_fix(80));
    await settle(tester);
    expect(drawn(tester), hasLength(4));
    expect(api.reads, [2000]);
  });

  testWidgets('there for the track a MOB starts', (tester) async {
    await pumpApp(tester);
    expect(find.byKey(_chip), findsNothing);
    api.recording = 'mobTrack';
    api.emitMob(_mob);
    await settle(tester);
    expect(find.byKey(_chip), findsOneWidget);
  });

  testWidgets('deleting the recorded track takes them away', (tester) async {
    recordingAlready();
    api.tracks['rec0'] = const TrackDto(id: 'rec0', name: 'Now', points: []);
    await pumpApp(tester);
    await tester.tap(find.byKey(_chip));
    await tester.pumpAndSettle();
    expect(find.byType(TracksScreen), findsOneWidget);
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('trackRow_rec0')),
        matching: find.byType(InkWell),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('trackRow_rec0')),
        matching: find.byTooltip('More'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('delete_rec0')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.byKey(_chip), findsNothing);
    expect(find.byKey(_line), findsNothing);
  });

  testWidgets('the shown recording track is not drawn twice', (tester) async {
    recordingAlready();
    api.tracks['rec0'] = TrackDto(
      id: 'rec0',
      name: 'Now',
      points: [
        TrackPointDto(pos: _at(0)),
        TrackPointDto(pos: _at(20)),
      ],
    );
    await pumpApp(tester);
    await tester.tap(find.byKey(_chip));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('trackRow_rec0')),
        matching: find.byType(InkWell),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('show_rec0')));
    await tester.pumpAndSettle();
    expect(find.byType(TrackLayer), findsOneWidget);
    // Nothing new since: the shown track is the whole of it.
    expect(find.byKey(_line), findsNothing);
    api.emitFix(_fix(50));
    await settle(tester);
    expect(drawn(tester), [_at(20).lat, _at(50).lat]);
  });

  testWidgets('hidden while a MOB point is placed', (tester) async {
    recordingAlready();
    await pumpApp(tester);
    api.emitMob(_mob);
    await settle(tester);
    final mob = tester.widget<ChartScreen>(find.byType(ChartScreen)).mob;
    mob.showChart();
    await settle(tester);
    mob.startPlacing('a');
    await settle(tester);
    expect(find.byKey(_chip), findsNothing);
    mob.cancelPlacing();
    await settle(tester);
    expect(find.byKey(_chip), findsOneWidget);
  });

  testWidgets('stays while a route is drawn', (tester) async {
    recordingAlready();
    await pumpApp(tester);
    await fromMenu(tester, 'menuNewRoute');
    expect(find.byKey(const Key('cancelEditButton')), findsOneWidget);
    expect(find.byKey(_chip), findsOneWidget);
    expect(find.byKey(_line), findsOneWidget);
  });

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final size in [const Size(360, 640), const Size(1400, 800)]) {
      for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
        final name = '${ui.name} ${size.width.toInt()} ${mode.name}';
        testWidgets('chip in its place: $name', (tester) async {
          if (ui == UiSize.compact) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            recordingAlready();
            final gpsOff = ValueNotifier<GpsOff?>(GpsOff.locationOff);
            addTearDown(gpsOff.dispose);
            await pumpApp(
              tester,
              size: size,
              ui: ui,
              mode: mode,
              gpsOff: gpsOff,
            );
            api.emitPluginJobs([_job()]);
            await settle(tester);
            expect(tester.takeException(), isNull);
            final chip = tester.getRect(find.byKey(_chip));
            final job = tester.getRect(find.byKey(const Key('jobChip_p')));
            expect(chip.bottom, lessThanOrEqualTo(job.top));
            final strip = tester.getRect(find.byKey(const Key('gpsOffBanner')));
            expect(chip.top, greaterThanOrEqualTo(strip.bottom));
            expect(
              chip.height,
              greaterThanOrEqualTo(ui == UiSize.comfortable ? 48 : 40),
            );
            expect(find.byKey(_chip).hitTestable(), findsOneWidget);
            for (final key in ['mobButton', 'menuButton', 'centreButton']) {
              for (final e in find.byKey(Key(key)).evaluate()) {
                final box = e.renderObject! as RenderBox;
                final rect = box.localToGlobal(Offset.zero) & box.size;
                expect(chip.overlaps(rect), isFalse, reason: key);
              }
            }
            if (mode == ColourModeDto.night) {
              final material = tester.widget<Material>(
                find
                    .descendant(
                      of: find.byKey(_chip),
                      matching: find.byType(Material),
                    )
                    .first,
              );
              final text = tester.widget<RichText>(
                find.descendant(
                  of: find.byKey(_chip),
                  matching: find.byType(RichText),
                ),
              );
              final side = (material.shape! as StadiumBorder).side.color;
              for (final c in [
                material.color!,
                side,
                text.text.style!.color!,
              ]) {
                expect(c.g, lessThan(0.3), reason: '$c');
                expect(c.b, lessThan(0.3), reason: '$c');
              }
            }
            final line = tester
                .widget<PolylineLayer>(find.byKey(_line))
                .polylines
                .single;
            final colors = Theme.of(tester.element(find.byKey(_chip)))
                .extension<DhruvaColors>()!;
            expect(line.color, colors.boat);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }
}
