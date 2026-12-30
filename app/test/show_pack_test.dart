// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #297: "Show" fits a pack's area, where detailed charts may draw
// nothing; the chart then zooms in to where the engine says they do.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/open_settings_row.dart';

const _folder = '/data/Charts/Lake';

void main() {
  late FakeEngineApi api;
  late MapController map;

  setUp(() {
    map = MapController();
    api = FakeEngineApi()
      ..sets = [
        LibrarySetDto(path: _folder, name: 'Lake', bytes: BigInt.from(1000000)),
      ]
      ..chartList = const [
        ChartInfoDto(
          path: '$_folder/a.kap',
          name: 'a',
          kind: ChartKindDto.bsb,
          south: 47,
          west: 9,
          north: 48,
          east: 10,
          scale: 4550,
        ),
      ];
  });
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    api.close();
  });

  /// Settings, Charts, the folder, Show: back on the chart.
  Future<void> show(WidgetTester tester, UiSize size, bool linux) async {
    if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialSize: size,
        mapController: map,
      ),
    );
    await tester.pumpAndSettle();
    final menu = find.byKey(const Key('menuButton'));
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    await tester.tap(find.byKey(const Key('menuPlace_settings')));
    await tester.pumpAndSettle();
    await openSettingsRow(tester, 'charts');
    await tester.ensureVisible(find.byKey(const Key('setRow0')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('setRow0')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('showSet')));
    await tester.pumpAndSettle();
  }

  /// The fitted pack area: its middle, far out.
  void expectFitted() {
    expect(map.camera.center.latitude, closeTo(47.5, 0.05));
    expect(map.camera.center.longitude, closeTo(9.5, 0.05));
    expect(map.camera.zoom, lessThan(12));
  }

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final at = '${size.name}${linux ? ' linux' : ''}';

      testWidgets('show goes on to where the charts draw $at', (tester) async {
        api.packViewAnswer = const PackViewDto(lat: 47.2, lon: 9.2, zoom: 13);
        await show(tester, size, linux);
        final (folder, area, z) = api.packViewRequests.single;
        expect(folder, _folder);
        expect((area.southDeg, area.westDeg), (47, 9));
        expect((area.northDeg, area.eastDeg), (48, 10));
        expect(z, lessThan(12));
        expect(map.camera.center.latitude, closeTo(47.2, 1e-6));
        expect(map.camera.center.longitude, closeTo(9.2, 1e-6));
        expect(map.camera.zoom, 13);
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('show stays on the area without an answer $at', (
        tester,
      ) async {
        await show(tester, size, linux);
        expect(api.packViewRequests, hasLength(1));
        expectFitted();
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('show stays on the area after an error $at', (tester) async {
        api
          ..packViewAnswer = const PackViewDto(lat: 47.2, lon: 9.2, zoom: 13)
          ..packViewError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'no',
          );
        await show(tester, size, linux);
        expectFitted();
        expect(tester.takeException(), isNull);
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('a late answer leaves a map that was moved $at', (
        tester,
      ) async {
        api
          ..packViewAnswer = const PackViewDto(lat: 47.2, lon: 9.2, zoom: 13)
          ..packViewGate = Completer<void>();
        await show(tester, size, linux);
        map.move(const LatLng(20, 70), 8);
        api.packViewGate!.complete();
        await tester.pumpAndSettle();
        expect(map.camera.center.latitude, closeTo(20, 1e-6));
        expect(map.camera.zoom, 8);
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }
}
