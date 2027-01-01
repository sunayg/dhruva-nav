// SPDX-License-Identifier: GPL-3.0-or-later

// The drafts strip and the draft sheet (plan stage 4, Task 18), and the
// file pick a plugin asks for. A draft is a proposal: nothing happens until
// a person taps Save, and the strip never pushes a safety strip away.

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/plugins/draft_sheet.dart';
import 'package:dhruva/plugins/drafts_strip.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

Uint8List _hash(int b) => Uint8List.fromList(List.filled(32, b));

DraftDto draftOf({
  String id = 'd1',
  int hashByte = 7,
  String? note = 'Fair wind all the way.',
  String name = 'To Goa',
  DraftKindDto kind = DraftKindDto.route,
  String sourceName = 'Range rings',
  String summary = 'a route of 3 points, 42 nm',
}) => DraftDto(
  id: id,
  plugin: ringsId,
  sourceName: sourceName,
  kind: kind,
  name: name,
  points: const [
    DraftPointDto(name: 'Start', at: LatLonDto(lat: 15.4, lon: 73.8)),
    DraftPointDto(name: 'Mid', at: LatLonDto(lat: 15.2, lon: 73.5)),
    DraftPointDto(name: 'End', at: LatLonDto(lat: 15.0, lon: 73.2)),
  ],
  pointCount: 3,
  summary: summary,
  note: note,
  createdMs: 1766000000000,
  hash: _hash(hashByte),
);

const _broken = DataStoreErrorDto(
  message: 'Marks, routes and tracks could not be opened.',
  canStartNew: true,
  cause: DataStoreCauseDto.damaged,
);

void main() {
  late FakeEngineApi api;
  late FakeAlarmService service;
  late FakeAlarmPlayer player;
  late FakeNoticeSound notices;
  late FakeSettingsPlatform files;

  setUp(() async {
    api = FakeEngineApi();
    service = FakeAlarmService();
    player = FakeAlarmPlayer();
    notices = FakeNoticeSound();
    files = FakeSettingsPlatform();
    await installInto(api, offerOf());
  });
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    Variant v, {
    Size view = const Size(800, 1200),
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: service,
        alarmPlayer: player,
        noticeSound: notices,
        settingsPlatform: files,
        initialMode: v.mode,
        initialInstrumentsFolded: false,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> drafted(WidgetTester tester, List<DraftDto> list) async {
    api.draftList = list;
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.draftsChanged,
        extensions: [],
        names: [],
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  group('the strip', () {
    eachVariant("shows the engine's sentence and a chevron", (tester, v) async {
      await pumpApp(tester, v);
      expect(find.byKey(const Key('draftsStrip')), findsNothing);
      await drafted(tester, [
        draftOf(summary: 'New route from Routing: 3 legs, 1.5 nm'),
      ]);
      expect(
        find.text('New route from Routing: 3 legs, 1.5 nm'),
        findsOneWidget,
      );
      expect(find.textContaining('Suggested by'), findsNothing);
      expect(find.textContaining('Show'), findsNothing);
      expect(
        find.descendant(
          of: find.byKey(const Key('draftsStrip')),
          matching: find.byIcon(Icons.chevron_right),
        ),
        findsOneWidget,
      );
      final strip = tester.getRect(find.byKey(const Key('draftsStrip')));
      expect(
        strip.height,
        greaterThanOrEqualTo(v.density == UiDensity.compact ? 40 : 56),
      );
      await drafted(tester, []);
      expect(find.byKey(const Key('draftsStrip')), findsNothing);
    });

    testWidgets('only the newest shows, with "and n more"', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [
        draftOf(id: 'new', summary: 'newest one'),
        draftOf(id: 'old1', summary: 'older one'),
        draftOf(id: 'old2', summary: 'oldest one'),
      ]);
      expect(find.textContaining('newest one'), findsOneWidget);
      expect(find.textContaining('older one'), findsNothing);
      expect(find.text('and 2 more'), findsOneWidget);
    });

    for (final density in UiDensity.values) {
      for (final beside in [false, true]) {
        testWidgets(
          'strip sits below anchor, GPS-off and SIMULATOR strips and never '
          'hides them [${density.name} ${beside ? 'landscape' : 'portrait'}]',
          (tester) async {
            final v = Variant(density, false, ColourModeDto.day);
            final gps = ValueNotifier<GpsOff?>(null);
            addTearDown(gps.dispose);
            api.boat = true;
            api.fix = const PositionFixDto(
              pos: LatLonDto(lat: 15, lon: 73.8),
              sogKn: 0,
              accuracyM: 5,
              timeMs: 1766000000000,
              source: FixSourceDto.device,
            );
            api.simulating.value = true;
            api.s52RestoreErrorText = 'Saved depths could not be read.';
            tester.view.physicalSize = const Size(800, 1400);
            tester.view.devicePixelRatio = 1;
            addTearDown(tester.view.reset);
            await tester.pumpWidget(
              DhruvaApp(
                api: api,
                gpsOff: gps,
                alarmService: service,
                alarmPlayer: player,
                noticeSound: notices,
                settingsPlatform: files,
                initialInstrumentsFolded: false,
                initialSize: v.density == UiDensity.compact
                    ? UiSize.compact
                    : UiSize.comfortable,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            await tester.tap(find.byKey(const Key('menuButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('menuPlace_anchor')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('dropAnchorButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pumpAndSettle();
            gps.value = GpsOff.locationOff;
            api.setDataStoreError(_broken);
            await tester.pump(const Duration(milliseconds: 100));
            tester.view.physicalSize = beside
                ? const Size(1300, 800)
                : const Size(700, 1300);
            await tester.pumpAndSettle();

            final safety = <Finder>[
              find.text('SIMULATOR — not real GPS'),
              find.byKey(const Key('gpsOffBanner')),
              find.byKey(const Key('s52RestoreStrip')),
              find.byKey(const Key('dataStoreStrip')),
              find.byType(AnchorStrip),
            ];
            for (final f in safety) {
              expect(f, findsOneWidget);
            }
            final before = [for (final f in safety) tester.getRect(f).top];

            // A draft and a notice come up.
            await drafted(tester, [draftOf()]);
            api.emitPluginEvent(
              PluginEventDto(
                kind: PluginEventKind.notice,
                notice: const PluginNoticeDto(
                  id: 1,
                  plugin: ringsId,
                  pluginName: 'Range rings',
                  title: 'Wind rising',
                  text: 'Over 25 kn at 14:00.',
                  level: PluginLevelDto.warning,
                  sound: false,
                  folded: 0,
                ),
                extensions: const [],
                names: const [],
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
            expect(find.byKey(const Key('draftsStrip')), findsOneWidget);
            expect(find.byKey(const Key('noticeBanner')), findsOneWidget);

            // Every safety strip is still there, where it was.
            for (var i = 0; i < safety.length; i++) {
              expect(safety[i], findsOneWidget, reason: '$i');
              expect(
                tester.getRect(safety[i]).top,
                closeTo(before[i], 0.5),
                reason: 'safety strip $i moved',
              );
            }
            // The plugin strips are below the lowest safety strip, the
            // drafts strip above the notice banner.
            final lowest = [for (final f in safety) tester.getRect(f).bottom]
                .reduce((a, b) => a > b ? a : b);
            final drafts = tester.getRect(find.byKey(const Key('draftsStrip')));
            final notice = tester.getRect(
              find.byKey(const Key('noticeBanner')),
            );
            expect(drafts.top, greaterThanOrEqualTo(lowest - 0.5));
            expect(notice.top, greaterThanOrEqualTo(drafts.bottom - 0.5));
            expect(v.floor, greaterThan(0));
          },
        );
      }
    }
  });

  group('the sheet', () {
    Future<void> open(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('draftsStrip')));
      await tester.pumpAndSettle();
    }

    eachVariant('shows the note under the plugin name', (tester, v) async {
      await pumpApp(tester, v);
      await drafted(tester, [draftOf()]);
      await open(tester);
      expect(find.byKey(const Key('draftSheet')), findsOneWidget);
      expect(
        find.text('“Fair wind all the way.” — Range rings'),
        findsOneWidget,
      );
      expect(find.text('Save'), findsOneWidget);
      expect(find.text('Discard'), findsOneWidget);
      for (final b in [
        find.byKey(const Key('draftApprove')),
        find.byKey(const Key('draftDismiss')),
      ]) {
        final r = tester.getRect(b);
        expect(r.height, greaterThanOrEqualTo(v.floor));
        expect(r.width, greaterThanOrEqualTo(v.floor));
      }
    });

    eachVariant('the list has no points: the sheet asks for them, once', (
      tester,
      v,
    ) async {
      await pumpApp(tester, v);
      await drafted(tester, [draftOf()]);
      // What the chart page read when the drafts changed: no points, and
      // nothing asked for.
      expect(api.drafts().single.points, isEmpty);
      expect(api.drafts().single.pointCount, 3);
      expect(api.draftPointRequests, isEmpty);
      await open(tester);
      expect(api.draftPointRequests, ['d1']);
      expect(find.text('Start'), findsOneWidget);
      expect(find.text('End'), findsOneWidget);
      // Position in the app's format, not raw decimals.
      expect(find.text('15°24.00′\u00a0N 073°48.00′\u00a0E'), findsOneWidget);
      // On the chart at the size of the theme, not a fixed one.
      final sizes = DhruvaSizes.of(
        tester.element(find.byKey(const Key('draftSheet'))),
      );
      final chart = find.byKey(const Key('draftOnChart'));
      final line = tester.widget<PolylineLayer>(
        find.descendant(of: chart, matching: find.byType(PolylineLayer)),
      );
      expect(line.polylines.single.strokeWidth, sizes.outlineWidth);
      final marks = tester.widget<MarkerLayer>(
        find.descendant(of: chart, matching: find.byType(MarkerLayer)),
      );
      expect(marks.markers, hasLength(3));
      for (final m in marks.markers) {
        expect((m.width, m.height), (sizes.draftMarker, sizes.draftMarker));
      }
      expect(sizes.draftMarker, v.density == UiDensity.compact ? 12 : 16);
      // The sheet is read again at no cost to the list.
      expect(api.draftPointRequests, ['d1']);
    });

    testWidgets('a draft gone before the sheet opens says so', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf()]);
      api.draftList = []; // answered elsewhere, and the event not seen yet
      await open(tester);
      expect(find.byKey(const Key('draftSheet')), findsNothing);
      expect(find.byKey(const Key('draftOnChart')), findsNothing);
      expect(find.text('No longer available.'), findsOneWidget);
    });

    testWidgets('a draft with no note shows none', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf(note: null)]);
      await open(tester);
      expect(find.textContaining('—'), findsNothing);
    });

    testWidgets('approve sends the shown hash', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf(hashByte: 7)]);
      await open(tester);
      // The plugin changes the proposal while the sheet is open: the hash
      // sent is still the one that was shown, so the engine refuses.
      api.draftList = [draftOf(hashByte: 9)];
      await tester.tap(find.byKey(const Key('draftApprove')));
      await tester.pumpAndSettle();
      expect(api.approvedDrafts, isEmpty);
      expect(find.byKey(const Key('draftSheet')), findsNothing);
      expect(
        find.text('Range rings changed this. Check it again.'),
        findsOneWidget,
      );
      // Never the engine's own words.
      expect(find.textContaining('invalid input'), findsNothing);
    });

    testWidgets('approve applies it and closes the sheet', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf(hashByte: 7)]);
      await open(tester);
      await tester.tap(find.byKey(const Key('draftApprove')));
      await tester.pumpAndSettle();
      expect(api.approvedDrafts, ['d1']);
      expect(api.approvedHashes['d1'], _hash(7));
      expect(find.byKey(const Key('draftSheet')), findsNothing);
      expect(find.byKey(const Key('draftsStrip')), findsNothing);
    });

    testWidgets('dismiss drops it', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf()]);
      await open(tester);
      await tester.tap(find.byKey(const Key('draftDismiss')));
      await tester.pumpAndSettle();
      expect(api.approvedDrafts, isEmpty);
      expect(api.drafts(), isEmpty);
      expect(find.byKey(const Key('draftSheet')), findsNothing);
    });

    testWidgets('the route is drawn dashed while the sheet is open', (
      tester,
    ) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf()]);
      expect(find.byKey(const Key('draftOnChart')), findsNothing);
      await open(tester);
      expect(find.byKey(const Key('draftOnChart')), findsOneWidget);
      await tester.tap(find.byKey(const Key('draftDismiss')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('draftOnChart')), findsNothing);
    });

    testWidgets('the sheet closes when its draft goes away', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      await drafted(tester, [draftOf()]);
      await open(tester);
      await drafted(tester, []); // the plugin was turned off
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('draftSheet')), findsNothing);
      expect(find.byKey(const Key('draftOnChart')), findsNothing);
    });
  });

  group('widgets alone', () {
    eachVariant('strip and sheet body in Night have no white', (
      tester,
      v,
    ) async {
      await pumpPage(
        tester,
        v,
        Scaffold(
          body: Column(
            children: [
              DraftsStrip(draft: draftOf(), more: 1, onShow: () {}),
              Expanded(
                child: SingleChildScrollView(
                  child: DraftSheetBody(
                    draft: draftOf(),
                    busy: false,
                    error: null,
                    onApprove: () {},
                    onDismiss: () {},
                  ),
                ),
              ),
            ],
          ),
        ),
      );
      expectFloor(tester, v.floor, 'draft ${v.name}');
      await expectNoWhite(tester, v);
    });
  });
}
