// SPDX-License-Identifier: GPL-3.0-or-later

// Proposals from AI apps in the drafts strip and sheet: the app is named as
// an AI app, the engine's warning is never cut, a changed proposal pauses
// Approve, and a proposal that goes away says so.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart' show AnchorStrip;
import 'package:dhruva/map/overlays.dart' show ActiveRouteLayer;
import 'package:dhruva/plugins/draft_sheet.dart';
import 'package:dhruva/plugins/drafts_strip.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

/// 40 characters each.
const _longApp = 'Passage planner with a very long name ab';
const _longRoute = 'Harbour Bay to the far side of the sound';

const _land = 'Leg 1 crosses land.';
const _notChecked = 'Not checked yet.';

DraftDto aiDraft({
  String id = 'a1',
  int hashByte = 7,
  String sourceName = 'Planner',
  String name = 'Harbour Bay',
  DraftKindDto kind = DraftKindDto.route,
  String summary = 'a route of 2 points, 4 nm',
  String? warning = _land,
  String? checkNote =
      'Leg 1 crosses land. Chart depths. The tide is not added.',
}) => DraftDto(
  id: id,
  plugin: '',
  sourceName: sourceName,
  kind: kind,
  name: name,
  points: const [
    DraftPointDto(name: 'Start', at: LatLonDto(lat: 15.4, lon: 73.8)),
    DraftPointDto(name: 'End', at: LatLonDto(lat: 15.0, lon: 73.2)),
  ],
  pointCount: 2,
  summary: summary,
  createdMs: 1766000000000,
  hash: Uint8List.fromList(List.filled(32, hashByte)),
  fromAi: true,
  warning: warning,
  checkNote: checkNote,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    Variant v, {
    Size view = const Size(800, 1200),
    ValueNotifier<String?>? gpsOff,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      RepaintBoundary(
        key: shot,
        child: DhruvaApp(
          api: api,
          gpsOff: gpsOff,
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
          noticeSound: FakeNoticeSound(),
          settingsPlatform: FakeSettingsPlatform(),
          initialMode: v.mode,
          initialInstrumentsFolded: false,
          initialSize: v.density == UiDensity.compact
              ? UiSize.compact
              : UiSize.comfortable,
        ),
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

  Future<void> open(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('draftsStrip')));
    await tester.pumpAndSettle();
  }

  bool canApprove(WidgetTester tester) =>
      tester
          .widget<FilledButton>(find.byKey(const Key('draftApprove')))
          .onPressed !=
      null;

  Future<void> approve(WidgetTester tester) async {
    await tester.ensureVisible(find.byKey(const Key('draftApprove')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('draftApprove')));
    await tester.pumpAndSettle();
  }

  /// The paragraph of [text] under [within] shows all of it.
  void expectWhole(WidgetTester tester, Finder within, String text) {
    final f = find.descendant(of: within, matching: find.text(text));
    expect(f, findsOneWidget);
    final p = tester.renderObject<RenderParagraph>(
      find.descendant(of: f, matching: find.byType(RichText)),
    );
    expect(p.didExceedMaxLines, isFalse);
    expect(p.maxLines, isNull);
    final line = tester.getRect(f);
    final box = tester.getRect(within);
    expect(box.top, lessThanOrEqualTo(line.top));
    expect(box.bottom, greaterThanOrEqualTo(line.bottom));
    expect(box.left, lessThanOrEqualTo(line.left));
    expect(box.right, greaterThanOrEqualTo(line.right));
  }

  eachVariant('strip and sheet name the AI app as an AI app', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [aiDraft(sourceName: 'Weather')]);
    expect(
      find.text('AI app “Weather” proposes: a route of 2 points, 4 nm · Show'),
      findsOneWidget,
    );
    await open(tester);
    expect(find.text('AI app “Weather” proposes'), findsOneWidget);
    expect(find.text('Weather proposes'), findsNothing);
    expect(find.text('Route: Harbour Bay'), findsOneWidget);
    expect(
      find.text('Leg 1 crosses land. Chart depths. The tide is not added.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('draftOnChart')), findsOneWidget);
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in ColourModeDto.values) {
        final v = Variant(density, linux, mode);
        testWidgets('land and not-checked warnings show whole in Day, Dusk '
            'and Night [${v.name}]', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          // The instrument row is wider than this phone at this text scale
          // (not this feature's). Every other layout error still fails.
          final report = FlutterError.onError!;
          FlutterError.onError = (d) {
            if (!d.toString().contains('instrument_strip.dart')) report(d);
          };
          try {
            await pumpApp(tester, v, view: phone);
            for (final (warning, note) in [
              (_land, _land),
              (_notChecked, null),
            ]) {
              await drafted(tester, [
                aiDraft(
                  sourceName: _longApp,
                  name: _longRoute,
                  summary: 'New route "$_longRoute", 1 leg, 41.0 nm',
                  warning: warning,
                  checkNote: note,
                ),
              ]);
              final strip = find.byKey(const Key('draftsStrip'));
              expectWhole(tester, strip, warning);
              final text = tester.widget<Text>(
                find.descendant(of: strip, matching: find.text(warning)),
              );
              final colours = Theme.of(tester.element(strip))
                  .extension<DhruvaColors>()!;
              expect(text.style!.color, colours.warning);
              expect(text.style!.fontWeight, FontWeight.w800);
              expect(
                find.descendant(
                  of: strip,
                  matching: find.byIcon(Icons.warning_amber),
                ),
                findsOneWidget,
              );
              // The warning is also on the sheet, once, before Approve.
              await tester.ensureVisible(strip);
              await tester.pumpAndSettle();
              await open(tester);
              final sheet = find.byKey(const Key('draftSheet'));
              await tester.ensureVisible(
                find.descendant(of: sheet, matching: find.text(warning)),
              );
              await tester.pumpAndSettle();
              expectWhole(tester, sheet, warning);
              expect(tester.takeException(), isNull);
              await drafted(tester, []);
              await tester.pumpAndSettle();
              ScaffoldMessenger.of(tester.element(find.byType(Scaffold).first))
                  .clearSnackBars();
              await tester.pumpAndSettle();
            }
          } finally {
            FlutterError.onError = report;
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }

  eachVariant('no white at night, tap targets hold', (tester, v) async {
    final draft = aiDraft(sourceName: _longApp, kind: DraftKindDto.startRoute);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: Column(
          children: [
            DraftsStrip(draft: draft, more: 1, onShow: () {}),
            Expanded(
              child: SingleChildScrollView(
                child: DraftSheetBody(
                  draft: draft,
                  busy: false,
                  error: 'Clear the MOB first',
                  onApprove: () {},
                  onDismiss: () {},
                ),
              ),
            ),
          ],
        ),
      ),
    );
    expectFloor(tester, v.floor, 'ai draft ${v.name}');
    await expectNoWhite(tester, v);
  });

  eachVariant('a finished check changes the open sheet and pauses Approve', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [aiDraft(warning: _notChecked, checkNote: null)]);
    await open(tester);
    final sheet = find.byKey(const Key('draftSheet'));
    expect(canApprove(tester), isTrue);

    await drafted(tester, [aiDraft(hashByte: 9)]);
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.descendant(of: sheet, matching: find.text(_notChecked)),
      findsNothing,
    );
    expect(
      find.descendant(of: sheet, matching: find.textContaining(_land)),
      findsOneWidget,
    );
    expect(canApprove(tester), isFalse);
    await tester.tap(find.byKey(const Key('draftApprove')));
    await tester.pump(const Duration(milliseconds: 700));
    expect(api.approvedDrafts, isEmpty);
    expect(canApprove(tester), isFalse);
    await tester.pump(const Duration(milliseconds: 400));
    expect(canApprove(tester), isTrue);
    await approve(tester);
    expect(api.approvedDrafts, ['a1']);
    expect(api.approvedHashes['a1']!.first, 9);
  });

  eachVariant('a follow draft says Start following and shows a refusal', (
    tester,
    v,
  ) async {
    api.routes['r1'] = const RouteDto(
      id: 'r1',
      name: 'Harbour Bay',
      points: [
        WaypointDto(
          id: 'w1',
          name: 'Start',
          pos: LatLonDto(lat: 15.4, lon: 73.8),
        ),
        WaypointDto(
          id: 'w2',
          name: 'End',
          pos: LatLonDto(lat: 15.0, lon: 73.2),
        ),
      ],
    );
    await pumpApp(tester, v);
    await drafted(tester, [
      aiDraft(kind: DraftKindDto.startRoute, warning: null, checkNote: null),
    ]);
    await open(tester);
    expect(find.text('Start following: Harbour Bay'), findsOneWidget);

    api.failApproveDraft = const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'Clear the MOB first',
    );
    await approve(tester);
    expect(find.text('Clear the MOB first'), findsOneWidget);
    expect(find.byKey(const Key('draftSheet')), findsOneWidget);
    expect(api.activeId, isNull);
    expect(find.byType(ActiveRouteLayer), findsNothing);

    api.failApproveDraft = null;
    await approve(tester);
    expect(find.byKey(const Key('draftSheet')), findsNothing);
    expect(api.activeId, 'r1');
    expect(find.byType(ActiveRouteLayer), findsOneWidget);
    expect(find.text('That proposal is gone.'), findsNothing);
  });

  eachVariant('a dropped follow draft closes the sheet with a message', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [aiDraft(kind: DraftKindDto.startRoute)]);
    await open(tester);
    await drafted(tester, []);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('draftSheet')), findsNothing);
    expect(find.byKey(const Key('draftOnChart')), findsNothing);
    expect(find.text('That proposal is gone.'), findsOneWidget);
  });

  eachVariant('a removed app is named on the sheet when Approve is refused', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [aiDraft()]);
    await open(tester);
    api.failApproveDraft = const BridgeError(
      kind: BridgeErrorKind.notFound,
      message: 'That app was removed, so its proposal is gone.',
    );
    await approve(tester);
    expect(
      find.text('That app was removed, so its proposal is gone.'),
      findsOneWidget,
    );
    expect(find.textContaining('changed this proposal'), findsNothing);
  });

  eachVariant('an Approve on old text is refused and the new text shown', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [aiDraft(warning: _notChecked, checkNote: null)]);
    await open(tester);
    // Checked again, and the event not seen yet.
    api.draftList = [aiDraft(hashByte: 9)];
    await approve(tester);
    expect(api.approvedDrafts, isEmpty);
    expect(
      find.text('This proposal changed. Look at it again.'),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('draftSheet')),
        matching: find.textContaining(_land),
      ),
      findsOneWidget,
    );
  });

  for (final density in UiDensity.values) {
    testWidgets('the strip stays under every safety strip [${density.name}]', (
      tester,
    ) async {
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
      await pumpApp(tester, v, view: const Size(700, 1400), gpsOff: gps);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuAnchor')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('dropAnchorButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      gps.value = 'Location is off';
      await tester.pumpAndSettle();

      final safety = <Finder>[
        find.text('SIMULATOR — not real GPS'),
        find.byKey(const Key('gpsOffBanner')),
        find.byKey(const Key('s52RestoreStrip')),
        find.byType(AnchorStrip),
      ];
      final before = [for (final f in safety) tester.getRect(f).top];
      await drafted(tester, [aiDraft(sourceName: _longApp)]);
      final drafts = tester.getRect(find.byKey(const Key('draftsStrip')));
      for (var i = 0; i < safety.length; i++) {
        expect(tester.getRect(safety[i]).top, closeTo(before[i], 0.5));
        expect(
          drafts.top,
          greaterThanOrEqualTo(tester.getRect(safety[i]).bottom - 0.5),
        );
      }
    });
  }

  eachVariant('a plugin draft looks as before', (tester, v) async {
    final plugin = DraftDto(
      id: 'p1',
      plugin: ringsId,
      sourceName: 'Range rings',
      kind: DraftKindDto.route,
      name: 'To Goa',
      points: aiDraft().points,
      pointCount: 2,
      summary: 'a route of 2 points, 42 nm',
      createdMs: 1766000000000,
      hash: Uint8List(32),
      fromAi: false,
    );
    await pumpApp(tester, v);
    await drafted(tester, [plugin]);
    expect(
      find.text('Range rings proposes: a route of 2 points, 42 nm · Show'),
      findsOneWidget,
    );
    expect(find.byIcon(Icons.warning_amber), findsNothing);
    await open(tester);
    expect(find.text('Range rings proposes'), findsOneWidget);
    expect(find.byKey(const Key('draftWarning')), findsNothing);
    expect(find.byKey(const Key('draftCheckNote')), findsNothing);
    await drafted(tester, []);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('draftSheet')), findsNothing);
    expect(find.text('That proposal is gone.'), findsNothing);
  });
}
