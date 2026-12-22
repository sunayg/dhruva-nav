// SPDX-License-Identifier: GPL-3.0-or-later

// The drafts strip and the draft sheet (plan stage 4, Task 18), and the
// file pick a plugin asks for. A draft is a proposal: nothing happens until
// a person taps Approve, and the strip never pushes a safety strip away.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/plugins/draft_sheet.dart';
import 'package:dhruva/plugins/drafts_strip.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_alarm.dart';
import 'fakes/fake_engine_api.dart';
import 'fakes/fake_notice_sound.dart';
import 'fakes/fake_settings_platform.dart';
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
  summary: summary,
  note: note,
  createdMs: 1766000000000,
  hash: _hash(hashByte),
);

const _broken = DataStoreErrorDto(
  message: 'Marks, routes and tracks could not be opened.',
  canStartNew: true,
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
    eachVariant('says who proposes what, with Show', (tester, v) async {
      await pumpApp(tester, v);
      expect(find.byKey(const Key('draftsStrip')), findsNothing);
      await drafted(tester, [draftOf()]);
      expect(
        find.text('Range rings proposes: a route of 3 points, 42 nm · Show'),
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
            final gps = ValueNotifier<String?>(null);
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
            tester.view.physicalSize = const Size(900, 1400);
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
            await tester.tap(find.text('Anchor'));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('dropAnchorButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pumpAndSettle();
            gps.value = 'Location is off';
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
      expect(find.text('Approve'), findsOneWidget);
      expect(find.text('Dismiss'), findsOneWidget);
      for (final b in [
        find.byKey(const Key('draftApprove')),
        find.byKey(const Key('draftDismiss')),
      ]) {
        final r = tester.getRect(b);
        expect(r.height, greaterThanOrEqualTo(v.floor));
        expect(r.width, greaterThanOrEqualTo(v.floor));
      }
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
        find.text('Range rings changed this proposal. Look at it again.'),
        findsOneWidget,
      );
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

  group('a plugin asks for a file', () {
    PluginEventDto pick(int req, {String title = 'Wind file'}) =>
        PluginEventDto(
          kind: PluginEventKind.pickFile,
          plugin: ringsId,
          req: req,
          title: title,
          extensions: const ['grb2', 'grib'],
          names: const [],
        );

    testWidgets('picked: the path goes back, the plugin name is in the title', (
      tester,
    ) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      files.pickedDataFile = '/home/x/wind.grb2';
      api.emitPluginEvent(pick(5));
      await tester.pump(const Duration(milliseconds: 100));
      expect(files.dataFileTitles, ['Range rings: Wind file']);
      expect(files.dataFileExtensions, [
        ['grb2', 'grib'],
      ]);
      expect(api.pickedFiles, [(5, '/home/x/wind.grb2')]);
    });

    testWidgets('cancelled: null goes back', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      files.pickedDataFile = null;
      api.emitPluginEvent(pick(6));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pickedFiles, [(6, null)]);
    });

    testWidgets('no picker here: null goes back', (tester) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      files.pickerMissing = true;
      api.emitPluginEvent(pick(7));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pickedFiles, [(7, null)]);
    });

    testWidgets('a second request while one is open is answered null', (
      tester,
    ) async {
      await pumpApp(
        tester,
        const Variant(UiDensity.compact, true, ColourModeDto.day),
      );
      files.pickedDataFile = '/home/x/a.grb2';
      files.holdDataFile = Completer<void>();
      api.emitPluginEvent(pick(1));
      await tester.pump(const Duration(milliseconds: 100));
      api.emitPluginEvent(pick(2));
      await tester.pump(const Duration(milliseconds: 100));
      // Only one picker was opened; the second was refused at once.
      expect(files.dataFileTitles, hasLength(1));
      expect(api.pickedFiles, [(2, null)]);
      files.holdDataFile!.complete();
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pickedFiles, [(2, null), (1, '/home/x/a.grb2')]);
      // The picker is free again.
      files.holdDataFile = null;
      api.emitPluginEvent(pick(3));
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.pickedFiles.last, (3, '/home/x/a.grb2'));
    });
  });
}
