// SPDX-License-Identifier: GPL-3.0-or-later

// While the data file is down the strip on top says why, once: nothing at
// the bottom repeats it, the lists say "Not available", and the depth strip
// asks for the safety depth to be checked.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/dhruva_page.dart' show actionErrorText;
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/menu_pages.dart';

const _reason =
    'Marks, routes and tracks could not be opened: database is locked. '
    'The file has not been changed.';

const _down = DataStoreErrorDto(
  message: _reason,
  canStartNew: false,
  cause: DataStoreCauseDto.inUse,
);

const _fix = PositionFixDto(
  pos: LatLonDto(lat: 18.9, lon: 72.8),
  accuracyM: 5,
  timeMs: 0,
  source: FixSourceDto.device,
);

const _engineError = BridgeError(kind: BridgeErrorKind.store, message: _reason);

/// The data calls fail as the engine's do while the file is down, or with
/// [other] when a test sets an unrelated failure.
class _Api extends FakeEngineApi {
  BridgeError? other;

  void _check() {
    if (other != null) throw other!;
    if (dataStoreErrorValue != null) throw _engineError;
  }

  @override
  Future<MarksInViewDto> marksInView(
    double south,
    double west,
    double north,
    double east,
    double zoom,
    double cellPx,
  ) async {
    _check();
    return super.marksInView(south, west, north, east, zoom, cellPx);
  }

  @override
  Future<MarkListDto> listMarksPage(
    int offset,
    int limit, {
    String? query,
    LatLonDto? near,
    bool byName = false,
  }) async {
    _check();
    return super.listMarksPage(
      offset,
      limit,
      query: query,
      near: near,
      byName: byName,
    );
  }

  @override
  Future<RouteListDto> listRoutesPage(int offset, int limit) async {
    _check();
    return super.listRoutesPage(offset, limit);
  }

  @override
  Future<List<TrackSummaryDto>> listTracks() async {
    _check();
    return super.listTracks();
  }

  @override
  Future<String> startTrack(String name) async {
    _check();
    return super.startTrack(name);
  }
}

void main() {
  late _Api api;

  setUp(() => api = _Api());
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    Size size = const Size(412, 820),
    ColourModeDto mode = ColourModeDto.day,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialMode: mode,
        initialSize: density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> menu(WidgetTester tester, String key) async {
    // A wide window shows the places in the sidebar, with no Menu button.
    final button = find.byKey(const Key('menuButton'));
    if (button.evaluate().isNotEmpty) {
      await tester.tap(button);
      await tester.pumpAndSettle();
    }
    await tester.ensureVisible(find.byKey(Key(key)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  test('only_the_data_files_own_error_becomes_not_available', () {
    // Up: every error is told as it is.
    expect(actionErrorText(api, _engineError), _reason);
    api.dataStoreErrorValue = _down;
    expect(actionErrorText(api, _engineError), 'Not available');
    const full = BridgeError(kind: BridgeErrorKind.store, message: 'disk full');
    expect(actionErrorText(api, full), 'disk full');
    const other = BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: _reason,
    );
    expect(actionErrorText(api, other), _reason);
  });

  testWidgets('the_reason_is_not_said_again_at_the_bottom', (tester) async {
    api.dataStoreErrorValue = _down;
    await pumpApp(tester);
    expect(find.byKey(const Key('dataStoreStrip')), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
    // The marks are asked for again when data changes: still nothing.
    api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets('an_action_says_only_not_available', (tester) async {
    api.dataStoreErrorValue = _down;
    await pumpApp(tester);
    api.emitFix(_fix); // Start track needs a position
    await tester.pump();
    await toggleTrackFromMenu(tester);
    expect(find.widgetWithText(SnackBar, 'Not available'), findsOneWidget);
    expect(find.textContaining('database is locked'), findsNothing);
  });

  testWidgets('another_failure_is_still_told_while_the_file_is_down', (
    tester,
  ) async {
    api.dataStoreErrorValue = _down;
    await pumpApp(tester);
    api.other = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    api.emitFix(_fix); // Start track needs a position
    await tester.pump();
    await toggleTrackFromMenu(tester);
    expect(find.widgetWithText(SnackBar, 'disk full'), findsOneWidget);
  });

  testWidgets('a_marks_read_failing_for_another_reason_is_told', (
    tester,
  ) async {
    api.failListWaypoints = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await pumpApp(tester);
    expect(find.textContaining('Could not read the marks'), findsOneWidget);
  });

  const lists = {
    'menuPlace_marks': 'No marks yet',
    'menuPlace_routes': 'No routes yet',
    'menuPlace_tracks': 'No tracks yet',
  };
  for (final MapEntry(key: entry, value: empty) in lists.entries) {
    for (final density in UiDensity.values) {
      for (final size in const [Size(412, 820), Size(1280, 800)]) {
        testWidgets('${entry}_is_not_available_${density.name}_'
            '${size.width.toInt()}', (tester) async {
          api.dataStoreErrorValue = _down;
          await pumpApp(tester, density: density, size: size);
          await menu(tester, entry);
          expect(find.text('Not available'), findsOneWidget);
          expect(find.text(empty), findsNothing);
          expect(find.textContaining('Could not read'), findsNothing);
          expect(find.textContaining('database is locked'), findsNothing);
          expect(find.byKey(const Key('marksTotal')), findsNothing);
          expect(find.byKey(const Key('dataStoreStrip')), findsOneWidget);

          // The file opens: the list comes back, from the event alone.
          api.setDataStoreError(null);
          await tester.pumpAndSettle();
          expect(find.text('Not available'), findsNothing);
          expect(find.text(empty), findsOneWidget);
          expect(tester.takeException(), isNull);
        });
      }
    }
  }

  testWidgets('a_list_open_when_the_file_fails_says_not_available', (
    tester,
  ) async {
    api.waypoints.add(
      const WaypointDto(
        id: 'a',
        name: 'Reef',
        pos: LatLonDto(lat: 1, lon: 2),
        sym: 'circle',
        note: '',
        createdMs: 0,
      ),
    );
    await pumpApp(tester);
    await menu(tester, 'menuPlace_marks');
    expect(find.text('Reef'), findsOneWidget);
    api.setDataStoreError(_down);
    await tester.pumpAndSettle();
    expect(find.text('Reef'), findsNothing);
    expect(find.text('Not available'), findsOneWidget);
    api.setDataStoreError(null);
    await tester.pumpAndSettle();
    expect(find.text('Reef'), findsOneWidget);
  });

  const depthWords = 'Check your safety depth. It is back to 3\u00a0m.';

  for (final density in UiDensity.values) {
    for (final linux in [false, true]) {
      for (final mode in ColourModeDto.values) {
        testWidgets('depth_strip_${density.name}_${mode.name}'
            '${linux ? '_as_linux' : ''}', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          api.s52RestoreErrorText = 'unreadable';
          await pumpApp(tester, density: density, mode: mode);
          expect(find.text(depthWords), findsOneWidget);
          final button = find.byKey(const Key('s52RestoreDepths'));
          final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
          expect(tester.getSize(button).height, greaterThanOrEqualTo(floor));
          expect(tester.getSize(button).width, greaterThanOrEqualTo(floor));
          await tester.tap(find.text('Depths'));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('chartLookPanel')), findsOneWidget);
          expect(find.byKey(const Key('s52RestoreNotice')), findsOneWidget);
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }

  testWidgets('the_depth_named_is_the_engines', (tester) async {
    api.s52 = const S52SettingsDto(
      shallowM: 1,
      safetyM: 2.5,
      deepM: 6,
      category: DisplayCategoryDto.standard,
      text: true,
      showNames: false,
      showLightDescriptions: false,
    );
    api.s52RestoreErrorText = 'unreadable';
    await pumpApp(tester);
    expect(
      find.text('Check your safety depth. It is back to 2.5\u00a0m.'),
      findsOneWidget,
    );
  });
}
