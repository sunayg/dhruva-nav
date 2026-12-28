// SPDX-License-Identifier: GPL-3.0-or-later

// Proposals from AI apps in the drafts strip and sheet: the app is named as
// an AI app, the engine's warning is never cut, a changed proposal pauses
// Approve, and a proposal that goes away says so.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_screen.dart'
    show AnchorStrip, MonitorLostStrip;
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

/// An engine that refuses Approve, having checked the draft again.
class _RefusingApi extends FakeEngineApi {
  @override
  Future<void> approveDraft(String id, Uint8List hash) async {
    draftList = [aiDraft(hashByte: 9)];
    throw const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'Clear the MOB first',
    );
  }
}

/// 40 characters each.
const _longApp = 'Passage planner with a very long name ab';
const _longRoute = 'Harbour Bay to the far side of the sound';

const _land = 'Leg 1 crosses land.';
const _changedText = 'This proposal changed. Look at it again.';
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

const _broken = DataStoreErrorDto(
  message: 'Marks, routes and tracks could not be opened.',
  canStartNew: true,
);

const _asks =
    'Weather wants to download: wind and pressure for the Arabian Sea, '
    'three days, every three hours\nFrom grib.bosun.io, nomads.ncep.noaa.gov';

DraftDto downloadDraft({String sourceName = 'My AI app'}) => DraftDto(
  id: 'd1',
  plugin: '',
  sourceName: sourceName,
  kind: DraftKindDto.pluginRun,
  name: 'Weather',
  points: const [],
  pointCount: 0,
  summary: _asks,
  createdMs: 1766000000000,
  hash: Uint8List.fromList(List.filled(32, 5)),
  fromAi: true,
);

/// An engine that will not start a download just now; the draft waits.
class _NoInternetApi extends FakeEngineApi {
  @override
  Future<void> approveDraft(String id, Uint8List hash) async {
    throw const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'Plugins may not use the internet',
    );
  }
}

/// An engine that starts a download's job when it is approved.
class _StartingApi extends FakeEngineApi {
  _StartingApi(this.jobState);

  final PluginJobState jobState;

  @override
  Future<void> approveDraft(String id, Uint8List hash) async {
    await super.approveDraft(id, hash);
    emitPluginJobs([
      PluginJobDto(plugin: 'weather', job: 9, state: jobState, text: ''),
    ]);
  }
}

const _manyHosts =
    'Weather wants to download: wind, pressure, waves, swell, rain and sea '
    'temperature for the whole of the Arabian Sea, ten days, every hour\n'
    'From grib.bosun.io, nomads.ncep.noaa.gov, ftp.weather.example.org, '
    'tiles.example.org, mirror.example.net, archive.example.com, '
    'data.example.org, cdn.example.net';

const _activeMob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm',
      number: 1,
      pressedAtMs: 1,
      pos: LatLonDto(lat: 15, lon: 73.8),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'm',
  guidance: MobGuidanceDto(
    distanceNm: 0.3,
    bearingDeg: 200,
    bearingMagDeg: 204,
    boat: LatLonDto(lat: 15.1, lon: 73.8),
  ),
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: false)],
  sounding: true,
  elapsedS: 65,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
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
              // The warning is also on the sheet, again above the buttons.
              await tester.ensureVisible(strip);
              await tester.pumpAndSettle();
              await open(tester);
              final again = find.byKey(const Key('draftWarningAtButtons'));
              await tester.ensureVisible(again);
              await tester.pumpAndSettle();
              expectWhole(tester, again, warning);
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

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final v = Variant(density, linux, ColourModeDto.day);
      for (final scale in [1.3, 1.5, 2.0]) {
        testWidgets('Approve and Dismiss are in one piece at large text '
            '[${v.name} $scale]', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          try {
            await pumpPage(
              tester,
              v,
              Scaffold(
                body: SingleChildScrollView(
                  child: DraftSheetBody(
                    draft: aiDraft(),
                    busy: false,
                    error: null,
                    onApprove: () {},
                    onDismiss: () {},
                  ),
                ),
              ),
            );
            for (final label in ['Approve', 'Dismiss']) {
              final word = tester.renderObject<RenderParagraph>(
                find.descendant(
                  of: find.text(label),
                  matching: find.byType(RichText),
                ),
              );
              expect(
                word.size.width,
                greaterThanOrEqualTo(
                  word.getMinIntrinsicWidth(double.infinity),
                ),
                reason: label,
              );
            }
            expectFloor(tester, v.floor, 'answers ${v.name}');
            expect(tester.takeException(), isNull);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }

  for (final (state, said) in [
    (PluginJobState.running, 'Download started'),
    (PluginJobState.waiting, 'Download is waiting to start'),
  ]) {
    eachVariant('an approved download says "$said"', (tester, v) async {
      await api.close();
      api = _StartingApi(state);
      await pumpApp(tester, v);
      await drafted(tester, [downloadDraft()]);
      await open(tester);
      await tester.ensureVisible(find.byKey(const Key('draftApprove')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('draftApprove')));
      // A running job's chip never stops turning, so nothing settles.
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.text(said), findsOneWidget);
      expect(find.text('Approved'), findsNothing);
    });
  }

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
        final v = Variant(density, linux, mode);
        testWidgets('a long download line on the chart leaves the armed '
            'anchor strip [${v.name}]', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          api.boat = true;
          api.fix = const PositionFixDto(
            pos: LatLonDto(lat: 15, lon: 73.8),
            sogKn: 0,
            accuracyM: 5,
            timeMs: 1766000000000,
            source: FixSourceDto.device,
          );
          final report = FlutterError.onError!;
          // The instrument row is wider than this phone at this text scale
          // (not this feature's). Every other layout error still fails.
          FlutterError.onError = (d) {
            if (!d.toString().contains('instrument_strip.dart')) report(d);
          };
          try {
            await pumpApp(tester, v, view: const Size(360, 900));
            await tester.tap(find.byKey(const Key('menuButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('menuAnchor')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('dropAnchorButton')));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pumpAndSettle();
            tester.platformDispatcher.textScaleFactorTestValue = 2;
            addTearDown(
              tester.platformDispatcher.clearTextScaleFactorTestValue,
            );
            await tester.pumpAndSettle();
            expect(find.byType(AnchorStrip), findsOneWidget);
            final before = tester.getRect(find.byType(AnchorStrip));

            final draft = DraftDto(
              id: 'd2',
              plugin: '',
              sourceName: _longApp,
              kind: DraftKindDto.pluginRun,
              name: 'Weather',
              points: const [],
              pointCount: 0,
              summary: _manyHosts,
              createdMs: 1766000000000,
              hash: Uint8List.fromList(List.filled(32, 5)),
              fromAi: true,
            );
            await drafted(tester, [draft]);
            await tester.pumpAndSettle();
            final strip = find.byKey(const Key('draftsStrip'));
            expectWhole(
              tester,
              strip,
              'AI app “$_longApp” proposes: $_manyHosts · Show',
            );
            expect(tester.getRect(find.byType(AnchorStrip)), before);
            expect(
              tester.getRect(strip).top,
              greaterThanOrEqualTo(before.bottom - 0.5),
            );
            expect(tester.takeException(), isNull);
          } finally {
            FlutterError.onError = report;
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }

  eachVariant('the download draft names the app, the plugin and the sites', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [downloadDraft()]);
    final line = 'AI app “My AI app” proposes: $_asks · Show';
    expectWhole(tester, find.byKey(const Key('draftsStrip')), line);
    await open(tester);
    final sheet = find.byKey(const Key('draftSheet'));
    expect(find.text('AI app “My AI app” proposes'), findsOneWidget);
    expect(find.text('Download: Weather'), findsOneWidget);
    expectWhole(tester, sheet, _asks);
    final yes = find.byKey(const Key('draftApprove'));
    expect(
      find.descendant(of: yes, matching: find.text('Download')),
      findsOneWidget,
    );
    expect(find.text('Approve'), findsNothing);
    expect(find.byKey(const Key('draftOnChart')), findsNothing);
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in ColourModeDto.values) {
        final v = Variant(density, linux, mode);
        testWidgets('the download draft is never cut, has no white at night '
            'and keeps its tap targets [${v.name}]', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          try {
            final draft = downloadDraft(sourceName: _longApp);
            await pumpPage(
              tester,
              v,
              Scaffold(
                body: SingleChildScrollView(
                  child: Column(
                    children: [
                      DraftsStrip(draft: draft, more: 0, onShow: () {}),
                      DraftSheetBody(
                        draft: draft,
                        busy: false,
                        error: 'Plugins may not use the internet',
                        onApprove: () {},
                        onDismiss: () {},
                      ),
                    ],
                  ),
                ),
              ),
            );
            expectWhole(
              tester,
              find.byKey(const Key('draftsStrip')),
              'AI app “$_longApp” proposes: $_asks · Show',
            );
            expectFloor(tester, v.floor, 'download strip ${v.name}');
            await expectNoWhite(tester, v);
            await tester.ensureVisible(find.byKey(const Key('draftApprove')));
            await tester.pumpAndSettle();
            // The word on the button is in one piece.
            final word = tester.renderObject<RenderParagraph>(
              find.descendant(
                of: find.text('Download'),
                matching: find.byType(RichText),
              ),
            );
            expect(
              word.size.width,
              greaterThanOrEqualTo(word.getMinIntrinsicWidth(double.infinity)),
            );
            expectFloor(tester, v.floor, 'download sheet ${v.name}');
            await expectNoWhite(tester, v);
            expect(tester.takeException(), isNull);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }

  eachVariant('a refused download keeps the sheet open with the reason', (
    tester,
    v,
  ) async {
    api = _NoInternetApi();
    await pumpApp(tester, v);
    await drafted(tester, [downloadDraft()]);
    await open(tester);
    await approve(tester);
    expect(find.byKey(const Key('draftSheet')), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('draftError')),
        matching: find.textContaining('Plugins may not use the internet'),
        matchRoot: true,
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('draftApprove')), findsOneWidget);
  });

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
    // In the check's note and again above the buttons.
    expect(
      find.descendant(of: sheet, matching: find.textContaining(_land)),
      findsNWidgets(2),
    );
    expect(find.text(_changedText), findsOneWidget);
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
    expect(find.text(_changedText), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('draftWarningAtButtons')),
        matching: find.text(_land),
      ),
      findsOneWidget,
    );
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final v = Variant(density, linux, ColourModeDto.day);
      testWidgets('a new warning is on screen before Approve works again '
          '[${v.name}]', (tester) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        // As above: the instrument row is too wide for this phone.
        final report = FlutterError.onError!;
        FlutterError.onError = (d) {
          if (!d.toString().contains('instrument_strip.dart')) report(d);
        };
        try {
          await pumpApp(tester, v, view: phone);
          await drafted(tester, [
            aiDraft(warning: _notChecked, checkNote: null),
          ]);
          await open(tester);
          final button = find.byKey(const Key('draftApprove'));
          await tester.ensureVisible(button);
          await tester.pumpAndSettle();
          expect(canApprove(tester), isTrue);

          // A long note pushes the buttons far down.
          await drafted(tester, [
            aiDraft(
              hashByte: 9,
              checkNote: '$_land ${'Chart depths are not checked. ' * 12}',
            ),
          ]);
          await tester.pump();
          final warning = find.descendant(
            of: find.byKey(const Key('draftWarningAtButtons')),
            matching: find.text(_land),
          );
          void expectOnScreen(Finder f) {
            final port = tester.getRect(
              find
                  .ancestor(
                    of: find.byKey(const Key('draftSheet')),
                    matching: find.byType(SingleChildScrollView),
                  )
                  .first,
            );
            final r = tester.getRect(f);
            expect(r.top, greaterThanOrEqualTo(port.top - 0.5));
            expect(r.bottom, lessThanOrEqualTo(port.bottom + 0.5));
            expect(r.bottom, lessThanOrEqualTo(phone.height));
          }

          expect(canApprove(tester), isFalse);
          expectOnScreen(warning);
          expectOnScreen(find.text(_changedText));
          await tester.pump(const Duration(milliseconds: 700));
          expect(canApprove(tester), isFalse);
          await tester.pump(const Duration(milliseconds: 400));
          expect(canApprove(tester), isTrue);
          expectOnScreen(warning);
          expect(tester.takeException(), isNull);
        } finally {
          FlutterError.onError = report;
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }

  testWidgets('the reason for a refusal stays when the draft then changes', (
    tester,
  ) async {
    await api.close();
    api = _RefusingApi();
    await pumpApp(
      tester,
      const Variant(UiDensity.compact, false, ColourModeDto.day),
    );
    await drafted(tester, [aiDraft(warning: _notChecked, checkNote: null)]);
    await open(tester);
    await approve(tester);
    expect(find.text(_changedText), findsOneWidget);
    expect(find.text('Clear the MOB first'), findsOneWidget);
  });

  eachVariant('Dismiss on an AI draft does not also say it is gone', (
    tester,
    v,
  ) async {
    await pumpApp(tester, v);
    await drafted(tester, [aiDraft()]);
    await open(tester);
    await tester.ensureVisible(find.byKey(const Key('draftDismiss')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('draftDismiss')));
    await tester.pumpAndSettle();
    expect(api.drafts(), isEmpty);
    expect(find.byKey(const Key('draftSheet')), findsNothing);
    expect(find.text('That proposal is gone.'), findsNothing);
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
      await pumpApp(tester, v, view: const Size(700, 1600), gpsOff: gps);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuAnchor')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('dropAnchorButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      gps.value = 'Location is off';
      api.setDataStoreError(_broken);
      api.emitMob(_activeMob);
      await tester.pump(const Duration(milliseconds: 100));
      // The MOB alarm sounds: Silence first, then Chart.
      await tester.tap(find.byKey(const Key('mobSilenceButton')));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tap(find.byKey(const Key('mobChartButton')));
      await tester.pumpAndSettle();

      final safety = <Finder>[
        find.text('SIMULATOR — not real GPS'),
        find.byKey(const Key('gpsOffBanner')),
        find.byKey(const Key('s52RestoreStrip')),
        find.byKey(const Key('dataStoreStrip')),
        find.byKey(const Key('mobStrip')),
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

      // The engine's events end: the monitor-lost strip comes, over the
      // drafts strip too.
      unawaited(api.close());
      await tester.pump(const Duration(milliseconds: 100));
      final lost = find.byType(MonitorLostStrip);
      expect(lost, findsOneWidget);
      expect(
        tester.getRect(find.byKey(const Key('draftsStrip'))).top,
        greaterThanOrEqualTo(tester.getRect(lost).bottom - 0.5),
      );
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
