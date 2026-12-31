// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/marks/mark_here.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tracks/tracks_screen.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/night_buttons.dart';
import 'fakes/test_view.dart';

TrackDto track(String id, String name, [List<(double, double)>? pts]) =>
    TrackDto(
      id: id,
      name: name,
      points: [
        for (final (lat, lon) in pts ?? [(18.9, 72.8), (19.0, 72.9)])
          TrackPointDto(
            pos: LatLonDto(lat: lat, lon: lon),
          ),
      ],
    );

/// "Recording", first on the row's grey line.
final _recordingNote = find.textContaining('Recording · ', findRichText: true);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester, {
    Size size = const Size(800, 1200),
    MapController? map,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: testView, api: api, mapController: map),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> openTracks(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Tracks'));
    await tester.pumpAndSettle();
  }

  Future<void> openTracksWide(WidgetTester tester) async {
    final k = find.byKey(const Key('menuPlace_tracks'));
    await tester.ensureVisible(k);
    await tester.pumpAndSettle();
    await tester.tap(k);
    await tester.pumpAndSettle();
  }

  Future<void> tapRow(WidgetTester tester, String id) async {
    await tester.tap(
      find
          .descendant(
            of: find.byKey(Key('trackRow_$id')),
            matching: find.byType(InkWell),
          )
          .first,
    );
    await tester.pumpAndSettle();
  }

  Future<void> rowMore(WidgetTester tester, String id, String item) async {
    await tester.tap(
      find.descendant(
        of: find.byKey(Key('trackRow_$id')),
        matching: find.byTooltip('More'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key('${item}_$id')));
    await tester.pumpAndSettle();
  }

  testWidgets('start_stop_from_top_button', (tester) async {
    await pumpApp(tester);
    api.emitFix(
      const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        timeMs: 0,
        source: FixSourceDto.device,
      ),
    );
    await tester.pumpAndSettle();
    await openTracks(tester);
    expect(
      find.descendant(
        of: find.byKey(const Key('trackToggleButton')),
        matching: find.text('Start track'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('trackToggleButton')));
    await tester.pumpAndSettle();
    expect(api.startedTracks, hasLength(1));
    // The label follows the engine.
    expect(find.text('Stop track'), findsOneWidget);
    await tester.tap(find.byKey(const Key('trackToggleButton')));
    await tester.pumpAndSettle();
    expect(api.stops, 1);
    expect(find.text('Start track'), findsOneWidget);
  });

  testWidgets('recording_track_first_and_said_on_its_grey_line', (
    tester,
  ) async {
    api.tracks['t1'] = track('t1', 'Morning');
    api.tracks['rec0'] = track('rec0', 'Now');
    api.recording = 'rec0';
    // With a position: else it says that it is paused.
    api.fix = const PositionFixDto(
      pos: LatLonDto(lat: 18.9, lon: 72.83),
      timeMs: 1766000000000,
      source: FixSourceDto.device,
    );
    await pumpApp(tester);
    await openTracks(tester);
    expect(_recordingNote, findsOneWidget);
    expect(
      tester.getTopLeft(find.byKey(const Key('trackRow_rec0'))).dy,
      lessThan(tester.getTopLeft(find.byKey(const Key('trackRow_t1'))).dy),
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('trackRow_t1')),
        matching: _recordingNote,
      ),
      findsNothing,
    );
  });

  testWidgets('mob_tracks_show_local_time_newest_first', (tester) async {
    // As the engine names it, in UTC.
    const stored = 'MOB 2026-12-31 07:11Z';
    api.tracks['old'] = track('old', stored);
    api.tracks['new'] = track('new', 'MOB 2026-12-31 07:11Z off the reef');
    api.trackStartedMs['old'] = 1000;
    api.trackStartedMs['new'] = 2000;
    await pumpApp(tester);
    await openTracks(tester);
    final shown =
        'MOB ${stampText(DateTime.utc(2026, 12, 31, 7, 11).toLocal())}';
    expect(find.text(shown), findsOneWidget);
    expect(find.text(stored), findsNothing);
    // A name a person typed is never changed.
    expect(find.text('MOB 2026-12-31 07:11Z off the reef'), findsOneWidget);
    expect(
      tester.getTopLeft(find.byKey(const Key('trackRow_new'))).dy,
      lessThan(tester.getTopLeft(find.byKey(const Key('trackRow_old'))).dy),
    );
    // Saving the shown name as it is leaves the stored one alone.
    await tapRow(tester, 'old');
    await rowMore(tester, 'old', 'rename');
    expect(
      tester
          .widget<TextField>(find.byKey(const Key('nameField')))
          .controller!
          .text,
      shown,
    );
    await tester.tap(find.byKey(const Key('okButton')));
    await tester.pumpAndSettle();
    expect(api.tracks['old']!.name, stored);
  });

  for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
    testWidgets('start_is_the_main_button_${mode.name}', (tester) async {
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(initialChartView: testView, api: api, initialMode: mode),
      );
      await tester.pump(const Duration(milliseconds: 100));
      // Start track needs a position.
      api.emitFix(
        const PositionFixDto(
          pos: LatLonDto(lat: 18.92, lon: 72.83),
          timeMs: 0,
          source: FixSourceDto.device,
        ),
      );
      await openTracks(tester);
      final button = find.byKey(const Key('trackToggleButton'));
      Finder kind(Type t) => find.descendant(
        of: button,
        matching: find.byType(t),
        matchRoot: true,
      );
      final day = mode == ColourModeDto.day;
      expect(kind(FilledButton), day ? findsOneWidget : findsNothing);
      expect(kind(OutlinedButton), day ? findsNothing : findsOneWidget);
      // Recording: Stop is outlined, with the red dot.
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(kind(FilledButton), findsNothing);
      expect(kind(OutlinedButton), findsOneWidget);
      expect(find.byKey(const Key('recordingDot')), findsOneWidget);
    });
  }

  testWidgets('delete_recording_asks_to_stop_first', (tester) async {
    api.tracks['rec0'] = track('rec0', 'Now');
    api.recording = 'rec0';
    await pumpApp(tester);
    await openTracks(tester);
    await tapRow(tester, 'rec0');
    await rowMore(tester, 'rec0', 'delete');
    expect(find.text('Stop recording and delete Now?'), findsOneWidget);
    // Cancel leaves it recording.
    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(api.trackCalls, isEmpty);
    expect(api.recording, 'rec0');
    // Yes: stop, then delete; the page stays.
    await rowMore(tester, 'rec0', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.trackCalls, ['delete']);
    expect(api.recording, isNull);
    expect(find.byKey(const Key('trackToggleButton')), findsOneWidget);
    expect(find.text('Start track'), findsOneWidget);
    expect(find.byKey(const Key('trackRow_rec0')), findsNothing);
  });

  testWidgets('failed_delete_of_recording_keeps_it_recording', (tester) async {
    api.tracks['rec0'] = track('rec0', 'Now');
    api.recording = 'rec0';
    api.failDeleteTrack = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'file busy',
    );
    await pumpApp(tester);
    await openTracks(tester);
    await tapRow(tester, 'rec0');
    await rowMore(tester, 'rec0', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.recording, 'rec0');
    expect(api.stops, 0);
    expect(find.text('file busy'), findsOneWidget);
    expect(find.byKey(const Key('trackRow_rec0')), findsOneWidget);
    expect(find.text('Stop track'), findsOneWidget);
  });

  testWidgets('late_failed_delete_shows_recording_stopped', (tester) async {
    api.tracks['rec0'] = track('rec0', 'Now');
    api.recording = 'rec0';
    api.failDeleteTrack = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'file busy',
    );
    api.failDeleteTrackAfterStop = true;
    await pumpApp(tester);
    await openTracks(tester);
    await tapRow(tester, 'rec0');
    await rowMore(tester, 'rec0', 'delete');
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.recording, isNull);
    expect(find.text('file busy'), findsOneWidget);
    expect(_recordingNote, findsNothing);
    expect(find.text('Start track'), findsOneWidget);
  });

  testWidgets('changes_tick_follows_recording', (tester) async {
    api.tracks['t1'] = track('t1', 'Morning');
    final tick = ValueNotifier<int>(0);
    addTearDown(tick.dispose);
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(
          ColourModeDto.day,
          density: UiDensity.comfortable,
        ),
        home: TracksScreen(
          api: api,
          shownId: null,
          changes: tick,
          onToggleTrack: () {},
          onShow: (_) {},
          onHide: () {},
          onDeleted: (_) {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Start track'), findsOneWidget);
    expect(_recordingNote, findsNothing);
    api.recording = 't1';
    tick.value++;
    await tester.pumpAndSettle();
    expect(find.text('Stop track'), findsOneWidget);
    expect(_recordingNote, findsOneWidget);
    api.recording = null;
    tick.value++;
    await tester.pumpAndSettle();
    expect(find.text('Start track'), findsOneWidget);
    expect(_recordingNote, findsNothing);
  });

  testWidgets('quick_sidebar_taps_draw_the_later_track', (tester) async {
    api.tracks['t1'] = track('t1', 'First');
    api.tracks['t2'] = track('t2', 'Second', [(10.0, 60.0), (10.1, 60.1)]);
    api.getTrackGates['t1'] = Completer<void>();
    await pumpApp(tester, size: const Size(1280, 800));
    await openTracksWide(tester);
    await tester.tap(
      find
          .descendant(
            of: find.byKey(const Key('trackRow_t1')),
            matching: find.byType(InkWell),
          )
          .first,
    );
    await tester.pump();
    await tapRow(tester, 't2');
    // The earlier, slower reply arrives last.
    api.getTrackGates['t1']!.complete();
    await tester.pumpAndSettle();
    // Of the tracks: the sidebar has a Hide of its own.
    expect(
      find.descendant(
        of: find.byType(TracksScreen),
        matching: find.text('Hide'),
      ),
      findsOneWidget,
    );
    // Row t2 is the shown one: its button reads Hide, t1's reads Show.
    expect(
      find.descendant(
        of: find.byKey(const Key('show_t2')),
        matching: find.text('Hide'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('delete_plain_track_asks_as_before', (tester) async {
    api.tracks['t1'] = track('t1', 'Morning');
    await pumpApp(tester);
    await openTracks(tester);
    await tapRow(tester, 't1');
    await rowMore(tester, 't1', 'delete');
    expect(find.text('Delete track?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(api.trackCalls, ['delete']);
    expect(find.byKey(const Key('trackToggleButton')), findsOneWidget);
  });

  testWidgets('duration_text', (tester) async {
    const min = 60000;
    api.tracks['a'] = track('a', 'A');
    api.tracks['b'] = track('b', 'B');
    api.tracks['c'] = track('c', 'C');
    api.tracks['d'] = track('d', 'D');
    for (final id in ['a', 'b', 'c', 'd']) {
      api.trackStartedMs[id] = 1766000000000;
    }
    api.trackEndedMs['a'] = 1766000000000 + 42 * min;
    api.trackEndedMs['b'] = 1766000000000 + 250 * min;
    api.trackEndedMs['c'] = 1766000000000 + 30000;
    await pumpApp(tester);
    await openTracks(tester);
    String detail(String id) => tester
        .widgetList<Text>(
          find.descendant(
            of: find.byKey(Key('trackRow_$id')),
            matching: find.byType(Text),
          ),
        )
        .map((t) => t.data)
        .firstWhere((s) => s!.contains('nm'))!;
    expect(detail('a'), '2.50 nm · 42 min');
    expect(detail('b'), '2.50 nm · 4 h 10 min');
    expect(detail('c'), '2.50 nm · 0 min');
    expect(detail('d'), '2.50 nm');
  });

  testWidgets('narrow_show_closes_page_and_draws', (tester) async {
    api.tracks['t1'] = track('t1', 'Morning');
    await pumpApp(tester);
    await openTracks(tester);
    await tapRow(tester, 't1');
    expect(find.text('Show on chart'), findsOneWidget);
    expect(find.byKey(const Key('export_t1')), findsOneWidget);
    await tester.tap(find.byKey(const Key('show_t1')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('trackToggleButton')), findsNothing);
    expect(find.byType(TrackLayer), findsOneWidget);
  });

  testWidgets('wide_tap_previews', (tester) async {
    api.tracks['t1'] = track('t1', 'Morning');
    api.tracks['t2'] = track('t2', 'Single', [(17.0, 71.0)]);
    final map = MapController();
    addTearDown(map.dispose);
    await pumpApp(tester, size: const Size(1280, 800), map: map);
    await openTracksWide(tester);
    await tapRow(tester, 't1');
    expect(map.camera.center.latitude, closeTo(18.95, 0.2));
    expect(map.camera.center.longitude, closeTo(72.85, 0.2));
    expect(find.byType(TrackLayer), findsOneWidget);
    // The list stays open; the main button now hides.
    expect(find.byKey(const Key('trackToggleButton')), findsOneWidget);
    // Of the tracks: the sidebar has a Hide of its own.
    expect(
      find.descendant(
        of: find.byType(TracksScreen),
        matching: find.text('Hide'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('show_t1')));
    await tester.pumpAndSettle();
    expect(find.byType(TrackLayer), findsNothing);
    expect(find.byKey(const Key('trackToggleButton')), findsOneWidget);
    expect(find.text('Show'), findsOneWidget);
    await tester.tap(find.byKey(const Key('show_t1')));
    await tester.pumpAndSettle();
    expect(find.byType(TrackLayer), findsOneWidget);
    // A one-point track is a point box.
    await tapRow(tester, 't2');
    expect(map.camera.center.latitude, closeTo(17.0, 1e-6));
    expect(map.camera.center.longitude, closeTo(71.0, 1e-6));
    expect(find.byKey(const Key('trackToggleButton')), findsOneWidget);
  });

  testWidgets('wide_window_but_page_not_in_sidebar_acts_narrow', (
    tester,
  ) async {
    api.tracks['t1'] = track('t1', 'Morning');
    final calls = <String>[];
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(
          ColourModeDto.day,
          density: UiDensity.comfortable,
        ),
        home: WideScope(
          child: TracksScreen(
            api: api,
            shownId: null,
            onToggleTrack: () {},
            onPreview: (_) => calls.add('preview'),
            onShow: (_) => calls.add('show'),
            onHide: () => calls.add('hide'),
            onDeleted: (_) {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tapRow(tester, 't1');
    expect(calls, isEmpty, reason: 'a row tap moves no hidden chart');
    expect(find.text('Show on chart'), findsOneWidget);
  });

  for (final run in ['comfortable', 'compact', 'linux']) {
    for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
      testWidgets('open_row_sizes_and_no_white_${run}_${mode.name}', (
        tester,
      ) async {
        if (run == 'linux') {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        final min = run == 'comfortable' ? 48.0 : 40.0;
        api.tracks['t1'] = track('t1', 'Morning');
        api.tracks['rec0'] = track('rec0', 'Now');
        api.recording = 'rec0';
        tester.view.physicalSize = const Size(800, 1200);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          DhruvaApp(
            initialChartView: testView,
            api: api,
            initialMode: mode,
            initialSize: switch (run) {
              'comfortable' => UiSize.comfortable,
              'compact' => UiSize.compact,
              _ => UiSize.auto,
            },
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await openTracks(tester);
        await tapRow(tester, 't1');
        expectOnlyMobFilledAtNight(
          tester,
          find.byType(TracksScreen),
          night: mode == ColourModeDto.night,
        );
        for (final k in [
          'trackToggleButton',
          'show_t1',
          'export_t1',
          'pageMenu',
        ]) {
          final size = tester.getSize(find.byKey(Key(k)));
          expect(size.height, greaterThanOrEqualTo(min), reason: k);
        }
        final more = find.descendant(
          of: find.byKey(const Key('trackRow_t1')),
          matching: find.byTooltip('More'),
        );
        expect(tester.getSize(more).height, greaterThanOrEqualTo(min));
        await tester.tap(more);
        await tester.pumpAndSettle();
        expect(
          tester.getSize(find.byKey(const Key('delete_t1'))).height,
          greaterThanOrEqualTo(min),
        );
        if (mode == ColourModeDto.night) {
          final white = <String>[];
          void walk(Element e) {
            final w = e.widget;
            void check(Color? c, String what) {
              if (c != null && c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5) {
                white.add('$what $c');
              }
            }

            if (w is Material) check(w.color, 'Material');
            if (w is DecoratedBox && w.decoration is BoxDecoration) {
              check((w.decoration as BoxDecoration).color, 'Box');
            }
            if (w is RichText) check(w.text.style?.color, 'Text');
            if (w is Icon) check(w.color ?? IconTheme.of(e).color, 'Icon');
            e.visitChildren(walk);
          }

          walk(tester.element(find.byType(TracksScreen)));
          walk(
            tester.element(
              find
                  .ancestor(
                    of: find.byKey(const Key('delete_t1')),
                    matching: find.byType(Material),
                  )
                  .first,
            ),
          );
          expect(white, isEmpty);
        }
        expect(tester.takeException(), isNull);
      });
    }
  }
}
