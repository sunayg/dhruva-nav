// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's button on a tapped place: first in the sheet a tap opens.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/position_text.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../fakes/test_view.dart';
import '../plugin_ui_support.dart';

const _id = 'org.example.harbours';
const _size = Size(800, 1000);
const _go = Key('placeButton_${_id}_go');
const _panel = 'main';

const _button = PlaceButtonDto(plugin: _id, command: 'go', title: 'Go there');
const _second = PlaceButtonDto(
  plugin: _id,
  command: 'remember',
  title: 'Remember this place for the way home',
);

const _buoy = ChartObjectDto(
  classAcronym: 'BOYLAT',
  className: 'Lateral buoy',
  name: 'Gong 4',
  prim: 'point',
  attributes: [],
);
const _cell = CellSummaryDto(
  name: 'US5NY1BE',
  edition: 3,
  update: 2,
  issueDate: '20260101',
  scale: 22000,
);

/// The chart screen's two sizes; each also with its own platform's density.
const _sizes = [
  Variant(UiDensity.compact, true, ColourModeDto.day),
  Variant(UiDensity.comfortable, false, ColourModeDto.day),
];

void main() {
  late FakeEngineApi api;
  // A tap opens a sheet only for something drawn: here there is.
  setUp(
    () => api = FakeEngineApi()
      ..placeButtonList = [_button]
      ..objectsAtResult = const ObjectsAtDto(objects: [], onObject: true),
  );
  tearDown(() => api.close());

  Future<void> start(WidgetTester tester, Variant v) async {
    tester.view.physicalSize = _size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  MapController map(WidgetTester tester) =>
      tester.widget<FlutterMap>(find.byType(FlutterMap)).mapController!;

  LatLng placeAt(WidgetTester tester, Offset global) => map(tester).camera
      .screenOffsetToLatLng(
        global - tester.getTopLeft(find.byType(FlutterMap)),
      );

  Offset middle(WidgetTester tester) =>
      tester.getCenter(find.byType(FlutterMap));

  Future<void> tapAt(WidgetTester tester, Offset at) async {
    await tester.tapAt(at);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
  }

  WaypointDto mark(String name, LatLng at) => WaypointDto(
    id: 'm',
    name: name,
    pos: LatLonDto(lat: at.latitude, lon: at.longitude),
  );

  for (final v in _sizes) {
    group(v.density.name, () {
      void both(String name, Future<void> Function(WidgetTester) body) {
        testWidgets(name, (tester) async {
          if (v.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            await body(tester);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }

      both('empty water: a plugin\'s place button is in the menu', (
        tester,
      ) async {
        api.objectsAtResult = const ObjectsAtDto(objects: []);
        await start(tester, v);
        await tapAt(tester, middle(tester));
        expect(find.byType(ChartObjectsSheet), findsNothing);
        expect(find.byKey(_go), findsNothing);
        await tester.tapAt(
          middle(tester),
          buttons: kSecondaryButton,
          kind: PointerDeviceKind.mouse,
        );
        await tester.pumpAndSettle();
        expect(
          find.descendant(of: find.byKey(_go), matching: find.text('Go there')),
          findsOneWidget,
        );
        expect(find.text('Chart objects'), findsNothing);
        expect(
          tester.getSize(find.byKey(_go)).height,
          greaterThanOrEqualTo(v.floor),
        );
      });

      both('a press refused with no words still says so', (tester) async {
        api.objectsAtResult = const ObjectsAtDto(objects: []);
        api.pressPlaceRefusal = '';
        await start(tester, v);
        await tapAt(tester, middle(tester));
        await tester.tapAt(
          middle(tester),
          buttons: kSecondaryButton,
          kind: PointerDeviceKind.mouse,
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(_go));
        await tester.pumpAndSettle();
        expect(find.text('Something went wrong. Try again.'), findsOneWidget);
      });

      both('empty water opens nothing when no plugin has one', (tester) async {
        api.placeButtonList = [];
        api.objectsAtResult = const ObjectsAtDto(objects: []);
        await start(tester, v);
        await tapAt(tester, middle(tester));
        expect(find.byType(ChartObjectsSheet), findsNothing);
      });

      both('the buttons sit above the objects', (tester) async {
        api.placeButtonList = [_button, _second];
        api.objectsAtResult = const ObjectsAtDto(
          cell: _cell,
          objects: [_buoy],
          onObject: true,
        );
        await start(tester, v);
        await tapAt(tester, middle(tester));
        final first = tester.getRect(find.byKey(_go));
        final second = tester.getRect(
          find.byKey(const Key('placeButton_${_id}_remember')),
        );
        expect(first.bottom, lessThanOrEqualTo(second.top));
        expect(
          second.bottom,
          lessThanOrEqualTo(
            tester.getRect(find.byKey(const Key('chartDetails'))).top,
          ),
        );
      });

      both('the button closes the sheet and sends the tapped place', (
        tester,
      ) async {
        await start(tester, v);
        final at = middle(tester) + const Offset(30, -50);
        final want = placeAt(tester, at);
        await tapAt(tester, at);
        await tester.tap(find.byKey(_go));
        await tester.pumpAndSettle();
        expect(find.byType(ChartObjectsSheet), findsNothing);
        final (plugin, command, place, name) = api.pressedPlaces.single;
        expect((plugin, command, name), (_id, 'go', null));
        expect(place.lat, closeTo(want.latitude, 1e-6));
        expect(place.lon, closeTo(want.longitude, 1e-6));
      });

      both('tapped near a mark, its place and name are sent', (tester) async {
        await start(tester, v);
        final at = middle(tester);
        // Beside the mark's own marker, still within the reach of a pick.
        final reach = DhruvaSizes.of(tester.element(find.byType(FlutterMap)))
            .pickRadius;
        final near = placeAt(tester, at + Offset(0, reach - 1));
        api.waypoints.add(mark('Old Quay', near));
        await tapAt(tester, at);
        await tester.tap(find.byKey(_go));
        await tester.pumpAndSettle();
        final (_, _, place, name) = api.pressedPlaces.single;
        expect(name, 'Old Quay');
        expect(place, LatLonDto(lat: near.latitude, lon: near.longitude));
      });

      const head = Key('placeHead');
      const where = Key('placePosition');
      String text(Key key) =>
          (find.byKey(key).evaluate().single.widget as Text).data!;
      String position(LatLonDto p) => '${formatLat(p.lat)} ${formatLon(p.lon)}';

      both('the sheet with place buttons is headed by the mark\'s name, its '
          'position under it', (tester) async {
        api.objectsAtResult = const ObjectsAtDto(
          cell: _cell,
          objects: [_buoy],
          onObject: true,
        );
        await start(tester, v);
        final at = middle(tester);
        final reach = DhruvaSizes.of(tester.element(find.byType(FlutterMap)))
            .pickRadius;
        final near = placeAt(tester, at + Offset(0, reach - 1));
        api.waypoints.add(mark('Old Quay', near));
        await tapAt(tester, at);
        expect(text(head), 'Old Quay');
        expect(
          text(where),
          position(LatLonDto(lat: near.latitude, lon: near.longitude)),
        );
        expect(
          tester.getRect(find.byKey(head)).bottom,
          lessThanOrEqualTo(tester.getRect(find.byKey(where)).top),
        );
        expect(
          tester.getRect(find.byKey(where)).bottom,
          lessThanOrEqualTo(tester.getRect(find.byKey(_go)).top),
        );
      });

      both('with no mark, by the position', (tester) async {
        await start(tester, v);
        final at = middle(tester) + const Offset(30, -50);
        final want = placeAt(tester, at);
        await tapAt(tester, at);
        expect(
          text(head),
          position(LatLonDto(lat: want.latitude, lon: want.longitude)),
        );
        expect(find.byKey(where), findsNothing);
        expect(
          tester.getRect(find.byKey(head)).bottom,
          lessThanOrEqualTo(tester.getRect(find.byKey(_go)).top),
        );
      });

      both('with no place button the sheet is as it was', (tester) async {
        api.placeButtonList = [];
        api.objectsAtResult = const ObjectsAtDto(
          cell: _cell,
          objects: [_buoy],
          onObject: true,
        );
        await start(tester, v);
        await tapAt(tester, middle(tester));
        expect(find.byType(ChartObjectsSheet), findsOneWidget);
        expect(find.byKey(head), findsNothing);
      });

      both('a mark\'s own sheet with a button says where it is', (
        tester,
      ) async {
        api.waypoints.add(mark('Old Quay', const LatLng(18.92, 72.83)));
        await start(tester, v);
        await tester.tap(find.byKey(const Key('mark_m')));
        await tester.pumpAndSettle();
        expect(text(where), position(const LatLonDto(lat: 18.92, lon: 72.83)));
      });

      both('tapped on a mark, its own sheet has the button', (tester) async {
        const at = LatLng(18.92, 72.83);
        api.waypoints.add(mark('Old Quay', at));
        await start(tester, v);
        await tester.tap(find.byKey(const Key('mark_m')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('markRename')), findsOneWidget);
        expect(
          tester.getSize(find.byKey(_go)).height,
          greaterThanOrEqualTo(v.floor),
        );
        expect(
          tester.getRect(find.byKey(_go)).bottom,
          lessThanOrEqualTo(
            tester.getRect(find.byKey(const Key('markGoTo'))).top,
          ),
        );
        await tester.tap(find.byKey(_go));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('markRename')), findsNothing);
        final (_, _, place, name) = api.pressedPlaces.single;
        expect(name, 'Old Quay');
        expect(place, const LatLonDto(lat: 18.92, lon: 72.83));
      });

      both('a refused press says so', (tester) async {
        api.pressPlaceRefusal = 'plugin busy';
        await start(tester, v);
        await tapAt(tester, middle(tester));
        await tester.tap(find.byKey(_go));
        await tester.pumpAndSettle();
        expect(find.byType(ChartObjectsSheet), findsNothing);
        expect(find.widgetWithText(SnackBar, 'plugin busy'), findsOneWidget);
        expect(tester.takeException(), isNull);
      });

      both('the panel the press opens comes up, though it was closed', (
        tester,
      ) async {
        await installInto(api, offerOf(manifest: manifestOf(id: _id)));
        api.pluginPanelList = const [
          PluginPanelInfoDto(
            menu: true,
            plugin: _id,
            panel: _panel,
            title: 'The panel',
          ),
        ];
        api.panels[(_id, _panel)] = const UiNodeDto(
          id: 'root',
          kind: UiKindDto.column,
          children: [],
          facts: [],
          columns: [],
          rows: [],
          options: [],
          cells: [],
          hints: [],
          pickRows: [],
        );
        await start(tester, v);
        const opens = PluginEventDto(
          kind: PluginEventKind.openPanel,
          plugin: _id,
          panel: _panel,
          extensions: [],
          names: [],
        );
        // The person opens it from the Menu and closes it.
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('menuExtra_$_id/$_panel')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('pluginPanelClose')));
        await tester.pumpAndSettle();
        expect(find.text('The panel'), findsNothing);
        api.emitPluginEvent(opens);
        await tester.pumpAndSettle();
        expect(find.text('The panel'), findsNothing, reason: 'closed stays so');

        await tapAt(tester, middle(tester));
        await tester.tap(find.byKey(_go));
        await tester.pumpAndSettle();
        api.emitPluginEvent(opens);
        await tester.pumpAndSettle();
        expect(find.text('The panel'), findsOneWidget);
      });
    });
  }

  group('the sheet', () {
    eachVariant(
      '360 px and text at 200 %: nothing cut off, no white at night',
      (tester, v) async {
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        await pumpPage(
          tester,
          v,
          Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => showChartObjectsSheet(
                  context,
                  const ObjectsAtDto(objects: []),
                  places: const [_button, _second],
                  place: (
                    at: const LatLonDto(lat: -18.92, lon: -172.83),
                    name: 'The old quay below the long white warehouse',
                  ),
                  onPlace: (_) {},
                ),
                child: const Text('open'),
              ),
            ),
          ),
        );
        await tester.tap(find.text('open'));
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        for (final key in const [Key('placeHead'), Key('placePosition')]) {
          final r = tester.getRect(find.byKey(key));
          expect(r.left, greaterThanOrEqualTo(0));
          expect(r.right, lessThanOrEqualTo(360));
        }
        // With text this large the buttons may be a scroll away.
        for (final b in [_button, _second]) {
          await tester.scrollUntilVisible(
            find.widgetWithText(FilledButton, b.title),
            100,
            scrollable: find
                .descendant(
                  of: find.byType(ChartObjectsSheet),
                  matching: find.byType(Scrollable),
                )
                .first,
          );
          await tester.pumpAndSettle();
          final button = tester.getRect(
            find.widgetWithText(FilledButton, b.title),
          );
          final words = tester.getRect(find.text(b.title));
          expect(button.height, greaterThanOrEqualTo(v.floor));
          expect(button.left, greaterThanOrEqualTo(0));
          expect(button.right, lessThanOrEqualTo(360));
          expect(words.top, greaterThanOrEqualTo(button.top));
          expect(words.bottom, lessThanOrEqualTo(button.bottom));
        }
        await expectNoWhite(tester, v);
      },
    );
  });
}
