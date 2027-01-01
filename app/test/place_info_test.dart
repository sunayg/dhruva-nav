// SPDX-License-Identifier: GPL-3.0-or-later

// What the sheet of a place says: its head, the order of what it shows, the
// plugin's values and where they are from, and the position.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/plugins/field_format.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const _land = ChartObjectDto(
  classAcronym: 'LNDARE',
  className: 'Land area',
  kind: 'Land',
  prim: 'area',
  attributes: [],
);
const _cell = CellSummaryDto(
  name: 'US5NY1BE',
  edition: 3,
  update: 2,
  issueDate: '20260101',
);
const _full = 'GFS 0.25°, run 18Z, +8 h · Wed 02:00';
const _short = 'GFS 0.25° · Wed 02:00';

void main() {
  test('never headed Land when there is water depth there', () {
    ObjectsAtDto found(double? min, double? max) => ObjectsAtDto(
      cell: _cell,
      objects: const [_land],
      main: 0,
      depthMinM: min,
      depthMaxM: max,
    );
    expect(chartObjectsTitle(found(2, 5)), '2 to 5 m');
    expect(chartObjectsTitle(found(null, null)), 'Land');
    expect(chartObjectsTitle(found(-2, 0)), 'Land');
  });

  test('a position breaks only between latitude and longitude', () {
    final words = placePositionText(const LatLonDto(lat: 41.5, lon: -71.3));
    expect(words.split(' '), ["41°30.00′\u00a0N", "071°18.00′\u00a0W"]);
  });

  for (final density in [DhruvaSizes.comfortable, DhruvaSizes.compact]) {
    testWidgets('depth, values, then a short source_${density.density.name}', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(412, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day, density: density.density),
          home: Scaffold(
            body: ChartObjectsSheet(
              cell: _cell,
              objects: const [],
              depthMinM: 4,
              depthMaxM: 4,
              fields: ValueNotifier(const [
                (
                  'Weather',
                  FieldBlock(
                    'w',
                    [FieldLine('Wind', '24 kn from 180°')],
                    [_full],
                    sources: [_short],
                  ),
                ),
              ]),
            ),
          ),
        ),
      );
      double top(String words) => tester.getTopLeft(find.text(words)).dy;
      expect(top('Depth here'), lessThan(top('24 kn from 180°')));
      expect(top('24 kn from 180°'), lessThan(top(_short)));
      expect(find.text(_full), findsNothing);
      // The plugin's name is a caption, smaller than what it says.
      expect(
        tester.widget<Text>(find.text('Weather')).style!.fontSize,
        lessThan(
          tester.widget<Text>(find.text('24 kn from 180°')).style!.fontSize!,
        ),
      );
      await tester.tap(find.text('Details'));
      await tester.pumpAndSettle();
      expect(find.text(_full), findsOneWidget);
    });
  }
}
