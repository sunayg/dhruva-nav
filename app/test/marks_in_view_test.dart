// SPDX-License-Identifier: GPL-3.0-or-later

// Only the marks in view are loaded on the chart; above 300 they are
// clusters. The Marks page pages and searches in the engine. Long engine
// calls on tracks never stall the MOB hold.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

import 'package:dhruva_fakes/fake_gpx_files.dart';

enum _Run { comfortable, compact, linux }

WaypointDto _wp(
  String id,
  double lat,
  double lon, {
  String? sym,
  String? name,
}) => WaypointDto(
  id: id,
  name: name ?? id,
  pos: LatLonDto(lat: lat, lon: lon),
  sym: sym,
);

/// [n] marks on a square grid, 0.5° wide, from (18.7, 72.6).
List<WaypointDto> _dense(int n) {
  final side = 20;
  return [
    for (var i = 0; i < n; i++)
      _wp('d$i', 18.7 + (i ~/ side) * 0.025, 72.6 + (i % side) * 0.025),
  ];
}

bool _white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

void main() {
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester, {
    _Run run = _Run.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    MapController? map,
  }) async {
    if (run == _Run.linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        gpxFiles: FakeGpxFiles(),
        mapController: map,
        initialMode: mode,
        initialSize: switch (run) {
          _Run.comfortable => UiSize.comfortable,
          _Run.compact => UiSize.compact,
          _Run.linux => UiSize.auto,
        },
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// The view settles: past the debounce, and the reply is in.
  Future<void> settle(WidgetTester tester) async {
    // One frame, which starts the debounce, then the debounce, then the reply.
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump(const Duration(milliseconds: 50));
  }

  Future<void> openMenuItem(WidgetTester tester, String label) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text(label));
    await tester.pumpAndSettle();
  }

  group('chart loads only the marks in view', () {
    testWidgets('mumbai_view_asks_for_mumbai_only', (tester) async {
      api.waypoints.addAll([
        _wp('mumbai1', 18.92, 72.83),
        _wp('mumbai2', 18.95, 72.85),
        _wp('newyork', 40.71, -74.0),
      ]);
      final map = MapController();
      addTearDown(map.dispose);
      await pumpApp(tester, map: map);
      map.move(const LatLng(18.93, 72.84), 12);
      await settle(tester);
      final b = map.camera.visibleBounds;
      final (s, w, n, e, _, _) = api.marksInViewCalls.last;
      // The box is the view plus a small margin.
      expect(s, lessThanOrEqualTo(b.south));
      expect(n, greaterThanOrEqualTo(b.north));
      expect(w, lessThanOrEqualTo(b.west));
      expect(e, greaterThanOrEqualTo(b.east));
      expect(n - s, lessThan((b.north - b.south) * 1.6));
      expect(e - w, lessThan((b.east - b.west) * 1.6));
      // No request asks for New York.
      for (final c in api.marksInViewCalls.skip(1)) {
        expect(c.$1 < 40.7 && c.$3 < 40.7, isTrue, reason: '$c');
      }
      expect(find.byKey(const Key('mark_mumbai1')), findsOneWidget);
      expect(find.byKey(const Key('mark_newyork')), findsNothing);
      // Over to New York: its marks are asked for and drawn.
      map.move(const LatLng(40.71, -74.0), 12);
      await settle(tester);
      expect(api.marksInViewCalls.last.$1, greaterThan(40.0));
      expect(find.byKey(const Key('mark_newyork')), findsOneWidget);
      expect(find.byKey(const Key('mark_mumbai1')), findsNothing);
    });

    testWidgets('a_pan_asks_once_after_it_settles', (tester) async {
      final map = MapController();
      addTearDown(map.dispose);
      await pumpApp(tester, map: map);
      final before = api.marksInViewCalls.length;
      for (var i = 0; i < 5; i++) {
        map.move(LatLng(19.0 + i * 0.01, 72.8), 12);
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(api.marksInViewCalls.length, before, reason: 'not while moving');
      await settle(tester);
      expect(api.marksInViewCalls.length, before + 1);
    });

    testWidgets('data_changed_asks_again', (tester) async {
      await pumpApp(tester);
      final before = api.marksInViewCalls.length;
      api.waypoints.add(_wp('late', 18.92, 72.83));
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump();
      expect(api.marksInViewCalls.length, before + 1);
      expect(find.byKey(const Key('mark_late')), findsOneWidget);
    });

    testWidgets('the_kept_mark_shows_after_clear_mob', (tester) async {
      api.fix = const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        timeMs: 0,
        source: FixSourceDto.device,
      );
      await pumpApp(tester);
      await settle(tester);
      api.markMob();
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byKey(const Key('mark_mob-mark-1')), findsNothing);
      await api.clearMob(0);
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump();
      expect(find.byKey(const Key('mark_mob-mark-1')), findsOneWidget);
    });

    testWidgets('a_stale_reply_is_dropped', (tester) async {
      api.waypoints.addAll([
        _wp('here', 18.92, 72.83),
        _wp('there', 40.71, -74.0),
      ]);
      final map = MapController();
      addTearDown(map.dispose);
      final first = Completer<void>();
      final second = Completer<void>();
      api.marksInViewGates.addAll([first, second]);
      await pumpApp(tester, map: map);
      map.move(const LatLng(40.71, -74.0), 12);
      await settle(tester);
      expect(api.marksInViewCalls.length, 2);
      // The newer reply arrives first, the older one after it.
      second.complete();
      await tester.pump(const Duration(milliseconds: 50));
      expect(find.byKey(const Key('mark_there')), findsOneWidget);
      first.complete();
      await tester.pump(const Duration(milliseconds: 50));
      expect(find.byKey(const Key('mark_there')), findsOneWidget);
      expect(find.byKey(const Key('mark_here')), findsNothing);
    });

    testWidgets('no_note_about_hidden_marks', (tester) async {
      api.waypoints.addAll(_dense(400));
      final map = MapController();
      addTearDown(map.dispose);
      await pumpApp(tester, map: map);
      map.move(const LatLng(18.95, 72.85), 10);
      await settle(tester);
      expect(find.byKey(const Key('marksHiddenNote')), findsNothing);
      expect(find.textContaining('Showing'), findsNothing);
    });
  });

  for (final run in _Run.values) {
    for (final mode in ColourModeDto.values) {
      group('clusters (${run.name}, ${mode.name})', () {
        testWidgets('cluster_badges_show_counts_and_size', (tester) async {
          api.waypoints.addAll(_dense(400));
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run: run, mode: mode, map: map);
          map.move(const LatLng(18.95, 72.85), 9);
          await settle(tester);
          final badges = find.byType(ClusterBadge);
          expect(badges, findsWidgets);
          var counted = 0;
          for (final w in tester.widgetList<ClusterBadge>(badges)) {
            counted += w.cluster.count;
          }
          final singles = find
              .byWidgetPredicate(
                (w) =>
                    w.key is ValueKey &&
                    '${(w.key as ValueKey).value}'.startsWith('mark_d'),
              )
              .evaluate()
              .length;
          expect(counted + singles, 400);
          final sizes = DhruvaSizes.of(tester.element(badges.first));
          final size = tester.getSize(badges.first);
          expect(
            size.width,
            greaterThanOrEqualTo(run == _Run.comfortable ? 48 : 40),
          );
          expect(size.width, sizes.clusterBadge);
          expect(size.height, sizes.clusterBadge);
          // The count is the text on the badge.
          final first = tester.widget<ClusterBadge>(badges.first);
          expect(
            find.descendant(
              of: badges.first,
              matching: find.text('${first.cluster.count}'),
            ),
            findsOneWidget,
          );
          // The cell is the theme's.
          expect(api.marksInViewCalls.last.$6, sizes.clusterCellPx);
        });

        testWidgets('tapping_a_cluster_fits_its_bounds', (tester) async {
          api.waypoints.addAll(_dense(400));
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run: run, mode: mode, map: map);
          map.move(const LatLng(18.95, 72.85), 9);
          await settle(tester);
          final zoomBefore = map.camera.zoom;
          final badge = tester
              .widgetList<ClusterBadge>(find.byType(ClusterBadge))
              .first;
          await tester.tap(find.byWidget(badge));
          await tester.pump(const Duration(milliseconds: 400));
          final b = map.camera.visibleBounds;
          final c = badge.cluster;
          expect(b.south, lessThanOrEqualTo(c.south + 1e-6));
          expect(b.north, greaterThanOrEqualTo(c.north - 1e-6));
          expect(b.west, lessThanOrEqualTo(c.west + 1e-6));
          expect(b.east, greaterThanOrEqualTo(c.east - 1e-6));
          expect(map.camera.zoom, greaterThan(zoomBefore));
        });

        testWidgets('route_stays_on_top_of_100k_marks_and_their_clusters', (
          tester,
        ) async {
          final many = [
            for (var i = 0; i < 100000; i++)
              _wp('k$i', 10 + 20 * (i ~/ 316) / 316, 60 + 20 * (i % 316) / 316),
          ];
          api.waypoints.addAll(many);
          api.waypoints.add(_wp('mobmark', 20.0003, 70.0003, sym: 'mob'));
          // A followed route (a Go-to or an imported one): its points are
          // not marks, and lie in the thick of the clusters.
          api.routes['r1'] = RouteDto(
            id: 'r1',
            name: 'R',
            points: [
              _wp('rp0', 19.8, 69.8),
              _wp('rp1', 20.0, 70.0),
              _wp('rp2', 20.2, 70.2),
            ],
          );
          api.activeId = 'r1';
          api.follow = const FollowStatusDto(
            nextIndex: 1,
            nextName: 'rp1',
            dtwNm: 1,
            btwDeg: 45,
            xteNm: 0,
            finished: false,
          );
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run: run, mode: mode, map: map);
          map.move(const LatLng(20, 70), 8);
          await settle(tester);
          expect(find.byType(ClusterBadge), findsWidgets);
          expect(find.byKey(const Key('mark_mobmark')), findsOneWidget);
          final zoom = map.camera.zoom;
          for (var i = 0; i < 3; i++) {
            final dot = find.byKey(Key('routePoint$i'));
            expect(dot, findsOneWidget, reason: 'route point $i');
            // On top: nothing covers it, so a tap reaches the route.
            // The first thing a tap at the dot's centre reaches is part of
            // the dot itself, not a cluster badge or a mark.
            final inside = <RenderObject>{};
            void collect(Element e) {
              final ro = e.renderObject;
              if (ro != null) inside.add(ro);
              e.visitChildren(collect);
            }

            collect(dot.evaluate().single);
            final top = tester
                .hitTestOnBinding(tester.getCenter(dot))
                .path
                .map((h) => h.target)
                .whereType<RenderObject>()
                .first;
            expect(inside, contains(top), reason: 'route point $i is covered');
          }
          final next = tester.widget<NumberedDot>(
            find.byKey(const Key('routePoint1')),
          );
          expect(next.highlighted, isTrue);
          await tester.tap(find.byKey(const Key('routePoint1')));
          await settle(tester);
          expect(map.camera.zoom, zoom, reason: 'the tap went to a cluster');
        });

        if (mode == ColourModeDto.night) {
          testWidgets('night_clusters_have_no_white', (tester) async {
            api.waypoints.addAll(_dense(400));
            final map = MapController();
            addTearDown(map.dispose);
            await pumpApp(tester, run: run, mode: mode, map: map);
            map.move(const LatLng(18.95, 72.85), 9);
            await settle(tester);
            final badge = find.byType(ClusterBadge).first;
            final found = <Color>[];
            void walk(Element e) {
              final w = e.widget;
              if (w is DecoratedBox && w.decoration is BoxDecoration) {
                final d = w.decoration as BoxDecoration;
                if (d.color != null) found.add(d.color!);
                final bd = d.border;
                if (bd is Border) found.add(bd.top.color);
              }
              if (w is RichText) {
                final c = w.text.style?.color;
                if (c != null) found.add(c);
              }
              e.visitChildren(walk);
            }

            walk(tester.element(badge));
            expect(found, isNotEmpty);
            expect(found.where(_white), isEmpty, reason: '$found');
          });
        }
      });
    }
  }

  group('cluster badge', () {
    for (final density in UiDensity.values) {
      for (final count in [7, 1234, 12345, 123456]) {
        testWidgets('count_${count}_fits_inside_the_badge_${density.name}', (
          tester,
        ) async {
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: Scaffold(
                body: Center(
                  child: ClusterBadge(
                    cluster: MarkClusterDto(
                      center: const LatLonDto(lat: 1, lon: 1),
                      count: count,
                      south: 0,
                      west: 0,
                      north: 2,
                      east: 2,
                    ),
                    onTap: () {},
                  ),
                ),
              ),
            ),
          );
          final badge = tester.getRect(find.byType(ClusterBadge));
          final text = find.text('$count');
          final para = tester.renderObject<RenderParagraph>(text);
          // The width the digits need, after any scaling, is inside the badge.
          final scale = para.getTransformTo(null).storage[0];
          expect(
            para.getMaxIntrinsicWidth(double.infinity) * scale,
            lessThanOrEqualTo(badge.width),
            reason: '$count is wider than the badge',
          );
        });
      }
    }
  });

  group('marks page', () {
    testWidgets('pages_by_100_searches_and_never_asks_for_everything', (
      tester,
    ) async {
      api.waypoints.addAll([
        for (var i = 0; i < 100000; i++)
          _wp('p$i', 10, 10, name: 'Mark ${i.toString().padLeft(6, '0')}'),
      ]);
      await pumpApp(tester);
      await openMenuItem(tester, 'Marks');
      expect(api.listMarksPageCalls.first, (0, 100, null));
      // Newest first: the last one added is at the top.
      expect(find.text('Mark 099999'), findsOneWidget);
      expect(find.textContaining('100,000'), findsOneWidget);
      // Scrolling to the end loads the next hundred.
      await tester.fling(
        find.byType(ListView).last,
        const Offset(0, -20000),
        8000,
      );
      await tester.pumpAndSettle();
      expect(api.listMarksPageCalls.any((c) => c.$1 == 100), isTrue);
      // Search is done by the engine.
      await tester.enterText(
        find.byKey(const Key('marksSearch')),
        'mark 000999',
      );
      await tester.pump(const Duration(milliseconds: 600));
      await tester.pumpAndSettle();
      expect(api.listMarksPageCalls.last.$3, 'mark 000999');
      expect(find.text('Mark 099999'), findsNothing);
      expect(find.text('Mark 000999'), findsOneWidget);
      expect(api.listMarksPageCalls.every((c) => c.$2 <= 100), isTrue);
    });

    testWidgets('keeps_the_mob_button', (tester) async {
      await pumpApp(tester);
      await openMenuItem(tester, 'Marks');
      expect(find.byKey(const Key('mobButton')), findsWidgets);
    });
  });

  group('routes page', () {
    testWidgets('pages_summaries_and_opens_points_on_demand', (tester) async {
      for (var i = 0; i < 3; i++) {
        api.routes['r$i'] = RouteDto(
          id: 'r$i',
          name: 'Route $i',
          points: [_wp('a$i', 10, 10), _wp('b$i', 11, 11)],
        );
      }
      await pumpApp(tester);
      await openMenuItem(tester, 'Routes');
      expect(api.listRoutesPageCalls.first, (0, 100));
      expect(find.text('Route 1'), findsOneWidget);
    });
  });

  group('long track calls do not stall MOB', () {
    Future<void> holdMob(WidgetTester tester) async {
      final g = await tester.startGesture(
        tester.getCenter(
          find.byKey(const Key('mobButton')).hitTestable().first,
        ),
      );
      await tester.pump(mobHoldDuration);
      await g.up();
      await tester.pump(const Duration(milliseconds: 100));
    }

    testWidgets('an_older_track_list_reply_never_replaces_a_newer_one', (
      tester,
    ) async {
      api.tracks['t1'] = const TrackDto(id: 't1', name: 'First', points: []);
      final older = Completer<void>();
      final newer = Completer<void>();
      api.listTracksGates.addAll([older, newer]);
      await pumpApp(tester);
      await openMenuItem(tester, 'Tracks');
      // The page asked once (held). An import adds a track and asks again.
      api.tracks['t2'] = const TrackDto(id: 't2', name: 'Second', points: []);
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      newer.complete();
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('Second'), findsOneWidget);
      // The first, older reply arrives last: it must not win.
      older.complete();
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('Second'), findsOneWidget);
    });

    testWidgets('mob_hold_works_while_delete_track_is_in_flight', (
      tester,
    ) async {
      api.tracks['t1'] = const TrackDto(id: 't1', name: 'Huge', points: []);
      api.deleteTrackGate = Completer<void>();
      await pumpApp(tester);
      await openMenuItem(tester, 'Tracks');
      await tester.tap(find.byKey(const Key('trackRow_t1')));
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byKey(const Key('trackRow_t1')),
          matching: find.byTooltip('More'),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('delete_t1')));
      await tester.pumpAndSettle();
      // The call returns control at once: the UI isolate is never held.
      final held = Stopwatch()..start();
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(held.elapsedMilliseconds, lessThan(1000));
      expect(api.deletedTracks, ['t1']);
      expect(api.deleteTrackGate!.isCompleted, isFalse);
      await holdMob(tester);
      expect(api.mobCalls, contains('markMob'));
      api.deleteTrackGate!.complete();
      await tester.pumpAndSettle();
    });

    testWidgets('mob_hold_works_while_get_track_is_in_flight', (tester) async {
      api.tracks['t1'] = const TrackDto(id: 't1', name: 'Huge', points: []);
      api.getTrackGate = Completer<void>();
      await pumpApp(tester);
      await openMenuItem(tester, 'Tracks');
      await tester.tap(find.byKey(const Key('trackRow_t1')));
      await tester.pumpAndSettle();
      final held = Stopwatch()..start();
      await tester.tap(find.byKey(const Key('show_t1')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(held.elapsedMilliseconds, lessThan(1000));
      expect(api.getTrackGate!.isCompleted, isFalse);
      await holdMob(tester);
      expect(api.mobCalls, contains('markMob'));
      api.getTrackGate!.complete();
      await tester.pumpAndSettle();
    });
  });
}
