// SPDX-License-Identifier: GPL-3.0-or-later

/// The list of saved marks a place is picked from.
library;

import 'dart:async';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/mark_pick.dart';
import 'package:dhruva/plugins/place_pick.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';

const _boat = LatLonDto(lat: 10, lon: 20);
const _search = Key('markPickSearch');

WaypointDto _mark(String id, String name, double lat, [double lon = 20]) =>
    WaypointDto(
      id: id,
      name: name,
      pos: LatLonDto(lat: lat, lon: lon),
    );

void main() {
  late FakeEngineApi api;
  late List<PickedPlaceResult> picked;

  setUp(() {
    api = FakeEngineApi();
    picked = [];
    api.waypoints.addAll([
      _mark('1', 'Zulu reef', 10.1),
      _mark('2', 'alpha dock', 10.5),
      _mark('3', 'Mike buoy', 10.2),
    ]);
  });
  tearDown(() => api.close());

  Widget list({LatLonDto? boat = _boat}) => Scaffold(
    body: MarkPickList(
      api: api,
      boat: boat,
      bearings: BearingMode.trueOnly,
      onPick: picked.add,
    ),
  );

  const day = Variant(UiDensity.compact, false, ColourModeDto.day);

  double top(WidgetTester tester, String name) =>
      tester.getTopLeft(find.text(name)).dy;

  Future<void> type(WidgetTester tester, String text) async {
    await tester.enterText(find.byKey(_search), text);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
  }

  testWidgets('nearest first, with distance and true bearing', (tester) async {
    await pumpPage(tester, day, list());
    await tester.pumpAndSettle();
    expect(top(tester, 'Zulu reef'), lessThan(top(tester, 'Mike buoy')));
    expect(top(tester, 'Mike buoy'), lessThan(top(tester, 'alpha dock')));
    expect(api.listMarksPageOrders.single, (_boat, true));
    final leg = api.rangeBearing(_boat, api.waypoints.first.pos);
    expect(leg.bearingDeg.round(), 0);
    expect(
      find.text('${leg.distanceNm.toStringAsFixed(2)} nm, 000°T from the boat'),
      findsOneWidget,
    );
  });

  testWidgets('with no position: by name, and no distance', (tester) async {
    await pumpPage(tester, day, list(boat: null));
    await tester.pumpAndSettle();
    expect(top(tester, 'alpha dock'), lessThan(top(tester, 'Mike buoy')));
    expect(top(tester, 'Mike buoy'), lessThan(top(tester, 'Zulu reef')));
    expect(api.listMarksPageOrders.single, (null, true));
    expect(find.textContaining('from the boat'), findsNothing);
  });

  testWidgets('a press gives the place and its name', (tester) async {
    await pumpPage(tester, day, list());
    await tester.pumpAndSettle();
    await tester.tap(find.text('Mike buoy'));
    expect(picked.single.name, 'Mike buoy');
    expect(picked.single.at, const LatLonDto(lat: 10.2, lon: 20));
  });

  testWidgets('a search that finds nothing says so', (tester) async {
    await pumpPage(tester, day, list());
    await tester.pumpAndSettle();
    await type(tester, 'dock');
    expect(find.text('alpha dock'), findsOneWidget);
    expect(find.text('Zulu reef'), findsNothing);
    await type(tester, 'nowhere');
    expect(find.text('No marks found'), findsOneWidget);
    expect(find.byKey(_search), findsOneWidget);
  });

  testWidgets('marks that cannot be read are told', (tester) async {
    api.failListWaypoints = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'broken',
    );
    await pumpPage(tester, day, list());
    await tester.pumpAndSettle();
    expect(find.text('Could not read the marks: broken'), findsOneWidget);
    expect(find.text('No marks found'), findsNothing);
  });

  testWidgets('with the data file down it says so, and comes back', (
    tester,
  ) async {
    await pumpPage(tester, day, list());
    await tester.pumpAndSettle();
    api.setDataStoreError(
      const DataStoreErrorDto(
        message: 'in use',
        canStartNew: false,
        cause: DataStoreCauseDto.inUse,
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Not available'), findsOneWidget);
    expect(find.text('Zulu reef'), findsNothing);
    api.setDataStoreError(null);
    await tester.pumpAndSettle();
    expect(find.text('Zulu reef'), findsOneWidget);
  });

  testWidgets('a slow old reply is dropped', (tester) async {
    final gate = api.listMarksPageGate = Completer<void>();
    await pumpPage(tester, day, list());
    api.listMarksPageGate = null;
    await type(tester, 'dock');
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('alpha dock'), findsOneWidget);
    expect(find.text('Zulu reef'), findsNothing);
  });

  testWidgets('more marks are loaded as the list is scrolled', (tester) async {
    for (var i = 0; i < 250; i++) {
      api.waypoints.add(_mark('m$i', 'far $i', 11 + i / 1000));
    }
    await pumpPage(tester, day, list());
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(
      find.text('far 249'),
      500,
      scrollable: find
          .descendant(
            of: find.byType(CustomScrollView),
            matching: find.byType(Scrollable),
          )
          .first,
    );
    expect(api.listMarksPageCalls.map((c) => c.$1), [0, 100, 200]);
  });

  eachVariant('fits, with big rows', (tester, v) async {
    api.waypoints.add(
      _mark('4', 'A very long name of an anchorage behind the island', 10.3),
    );
    await pumpPage(tester, v, list());
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'mark list ${v.name}');
    await expectNoWhite(tester, v);
  });

  for (final size in [const Size(360, 400), const Size(320, 568)]) {
    testWidgets('200 % text fits on $size', (tester) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await pumpPage(tester, day, list(), view: size);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  }
}
