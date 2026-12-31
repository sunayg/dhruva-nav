// SPDX-License-Identifier: GPL-3.0-or-later

// The sheet of a tapped chart object: its name first, its light as on a
// paper chart and the depth there; the rest under a folded Details. Open
// water shows the depth as the title. In both UI sizes, with large text and
// in Night.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/plugins/field_format.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/dhruva_sheet.dart' show SheetTitle;
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const _cell = CellSummaryDto(
  name: 'US5RI1CD',
  edition: 7,
  update: 0,
  issueDate: '20260101',
  scale: 20000,
);

const _cancelled =
    'This chart has been cancelled by its producer and should '
    'not be used.';

const _cm93 = CellSummaryDto(
  name: 'D1',
  edition: 2015,
  update: 0,
  issueDate: '',
  scale: 100000,
  sourceLabel: 'CM93 (not official), D 1, 2015',
);

const _area = Cm93AreaDto(
  key: 'set|D 1',
  label: 'D 1',
  scale: 100000,
  year: 2015,
  eastM: 30,
  northM: -20,
  wgsEastM: 4,
  wgsNorthM: -5,
);

ChartObjectDto _buoy({
  String? name = 'R 12',
  List<String> lights = const ['Fl R 4s 4M'],
  int? area,
}) => ChartObjectDto(
  classAcronym: 'BOYLAT',
  className: 'Buoy, lateral',
  kind: 'Red buoy',
  name: name,
  prim: 'point',
  lightLines: lights,
  areaIndex: area,
  attributes: const [
    ObjectAttributeDto(acronym: 'COLOUR', name: 'Colour', value: 'red'),
  ],
);

const _depare = ChartObjectDto(
  classAcronym: 'DEPARE',
  className: 'Depth area',
  kind: 'Depth area',
  prim: 'area',
  attributes: [
    ObjectAttributeDto(
      acronym: 'DRVAL1',
      name: 'Depth range value 1',
      value: '6 m',
    ),
  ],
);

void main() {
  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final name = '${density.name}${linux ? '_on_linux' : ''}';
      final sizes = DhruvaSizes.forDensity(density);

      Future<void> pump(
        WidgetTester tester, {
        List<ChartObjectDto>? objects,
        int? main = 0,
        double? minM = 6,
        double? maxM = 10,
        CellSummaryDto cell = _cell,
        List<Cm93AreaDto> areas = const [],
        List<(String, FieldBlock)> fields = const [],
        void Function(Cm93AreaDto)? onAdjust,
        ColourModeDto mode = ColourModeDto.day,
        Size view = const Size(412, 820),
        double textScale = 1,
      }) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        tester.view.physicalSize = view;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final found = ObjectsAtDto(
          cell: cell,
          objects: objects ?? [_buoy(), _depare],
          areas: areas,
          main: main,
          depthMinM: minM,
          depthMaxM: maxM,
        );
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(mode, density: density),
            builder: (context, child) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: TextScaler.linear(textScale)),
              child: child!,
            ),
            home: Scaffold(
              // The title as the sheet's header shows it.
              body: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (chartObjectsTitle(found) case final title?)
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 24),
                      child: SheetTitle(title),
                    ),
                  Expanded(
                    child: ChartObjectsSheet(
                      cell: cell,
                      objects: found.objects,
                      main: main,
                      depthMinM: minM,
                      depthMaxM: maxM,
                      areas: areas,
                      fields: ValueNotifier(fields),
                      onAdjust: onAdjust,
                    ),
                  ),
                ],
              ),
            ),
          ),
        );
        await tester.pump();
      }

      Future<void> unfold(WidgetTester tester) async {
        await tester.ensureVisible(find.text('Details'));
        await tester.pump();
        await tester.tap(find.text('Details'));
        await tester.pumpAndSettle();
      }

      double y(WidgetTester tester, String text) =>
          tester.getTopLeft(find.text(text)).dy;

      testWidgets('a lit buoy: name, light, depth, then Details_$name', (
        tester,
      ) async {
        await pump(tester);
        expect(find.text('Red buoy'), findsOneWidget);
        final order = [
          for (final t in [
            'R 12',
            'Fl R 4s 4M',
            'Light',
            '6 to 10 m',
            'Depth here',
            'Details',
          ])
            y(tester, t),
        ];
        expect(order, [...order]..sort());
        // Folded: no codes, no other objects, no chart.
        expect(find.textContaining('Colour'), findsNothing);
        expect(find.text('Depth area'), findsNothing);
        expect(find.textContaining('US5RI1CD'), findsNothing);
        expect(find.text('Chart objects'), findsNothing);
        await unfold(tester);
        expect(find.text('Type: Buoy, lateral'), findsOneWidget);
        expect(find.text('Colour: red'), findsOneWidget);
        expect(find.text('Depth area'), findsOneWidget);
        const chart = 'US5RI1CD · edition 7 · update 0 · 1:20000';
        expect(y(tester, chart), greaterThan(y(tester, 'Depth area')));
        // Left aligned, all on one edge.
        final left = tester.getTopLeft(find.text('R 12')).dx;
        for (final t in [
          'Details',
          'Type: Buoy, lateral',
          'Colour: red',
          'Depth area',
          chart,
        ]) {
          expect(tester.getTopLeft(find.text(t)).dx, left, reason: t);
        }
        expect(tester.takeException(), isNull);
      });

      testWidgets('Details is a full tap target and folds again_$name', (
        tester,
      ) async {
        await pump(tester);
        final row = find.byKey(const Key('chartDetails'));
        final min = density == UiDensity.compact ? 40.0 : 48.0;
        expect(tester.getSize(row).height, greaterThanOrEqualTo(min));
        expect(
          tester.getSize(row).height,
          greaterThanOrEqualTo(sizes.sheetRow),
        );
        await unfold(tester);
        await unfold(tester);
        expect(find.text('Colour: red'), findsNothing);
      });

      testWidgets('a sector light keeps every line_$name', (tester) async {
        const lines = [
          'Fl W 4s 12M, seen on 000°–090°',
          'Fl R 4s 9M, seen on 090°–180°',
          'Fl G 4s 9M, seen on 180°–360°',
        ];
        await pump(tester, objects: [_buoy(lights: lines)]);
        for (final l in lines) {
          expect(find.text(l), findsOneWidget);
        }
        expect(find.text('Light'), findsOneWidget);
      });

      testWidgets('an unlit buoy says nothing of a light_$name', (
        tester,
      ) async {
        await pump(tester, objects: [_buoy(name: null, lights: const [])]);
        // No name: what it is is the title, once.
        expect(find.text('Red buoy'), findsOneWidget);
        expect(find.text('Light'), findsNothing);
        expect(find.text('6 to 10 m'), findsOneWidget);
      });

      testWidgets('open water: the depth is the title_$name', (tester) async {
        await pump(tester, objects: [_depare], main: null, minM: 10, maxM: 20);
        expect(find.text('10 to 20 m'), findsOneWidget);
        expect(y(tester, '10 to 20 m'), lessThan(y(tester, 'Depth here')));
        final title = tester.widget<Text>(find.text('10 to 20 m'));
        final theme = Theme.of(tester.element(find.text('Details')));
        expect(title.style?.fontSize, theme.textTheme.headlineSmall?.fontSize);
        expect(find.text('Depth area'), findsNothing);
        await unfold(tester);
        expect(find.text('Depth area'), findsOneWidget);
      });

      testWidgets('depth unknown: no number_$name', (tester) async {
        await pump(tester, minM: null, maxM: null);
        expect(find.text('Depth here'), findsNothing);
        expect(find.textContaining(RegExp(r'\d m\b')), findsNothing);
        await pump(tester, objects: [_depare], main: 0, minM: null, maxM: null);
        expect(find.text('Depth area'), findsOneWidget);
        expect(find.text('Depth here'), findsNothing);
      });

      testWidgets('the depth over a wreck is shown first_$name', (
        tester,
      ) async {
        await pump(
          tester,
          objects: [
            const ChartObjectDto(
              classAcronym: 'WRECKS',
              className: 'Wreck',
              kind: 'Wreck',
              prim: 'point',
              soundingM: 1.2,
              attributes: [],
            ),
          ],
        );
        expect(y(tester, '1.2 m'), lessThan(y(tester, '6 to 10 m')));
        expect(find.text('Depth over it'), findsOneWidget);
      });

      testWidgets('a danger beside the buoy is told while folded_$name', (
        tester,
      ) async {
        ChartObjectDto near(String what, {double? soundingM}) => ChartObjectDto(
          classAcronym: what,
          className: what,
          kind: what,
          prim: 'point',
          soundingM: soundingM,
          notice: true,
          attributes: const [],
        );
        await pump(
          tester,
          objects: [
            _buoy(),
            _depare,
            near('Wreck', soundingM: 1.2),
            near('Restricted area'),
          ],
        );
        expect(find.text('Colour: red'), findsNothing, reason: 'folded');
        expect(
          find.text('Also here: Wreck, 1.2 m; Restricted area'),
          findsOneWidget,
        );
        // The same in open water, and nothing when there is none.
        await pump(tester, objects: [_depare, near('Wreck')], main: null);
        expect(find.text('Also here: Wreck'), findsOneWidget);
        await pump(tester);
        expect(find.byKey(const Key('alsoHere')), findsNothing);
      });

      testWidgets('a cancelled cell warns above the light_$name', (
        tester,
      ) async {
        await pump(
          tester,
          cell: const CellSummaryDto(
            name: 'US5RI1CD',
            edition: 7,
            update: 0,
            issueDate: '20260101',
            warning: _cancelled,
          ),
        );
        expect(y(tester, _cancelled), lessThan(y(tester, 'Fl R 4s 4M')));
        final warning = tester.widget<Text>(find.text(_cancelled));
        final theme = Theme.of(tester.element(find.text(_cancelled)));
        expect(warning.style?.color, theme.colorScheme.error);
      });

      testWidgets('CM93: offset on top, Adjust under Details_$name', (
        tester,
      ) async {
        final tapped = <Cm93AreaDto>[];
        await pump(
          tester,
          cell: _cm93,
          areas: const [_area],
          objects: [_buoy(area: 0)],
          onAdjust: tapped.add,
        );
        for (final t in [
          'CM93 chart, not official.',
          'Position adjusted by you: 30 m E, 20 m S',
          "Chart's own WGS 84 shift: 4 m E, 5 m S",
        ]) {
          expect(y(tester, t), lessThan(y(tester, 'Fl R 4s 4M')), reason: t);
        }
        await unfold(tester);
        expect(find.text('CM93 area D 1 · 1:100000'), findsOneWidget);
        expect(find.text('CM93 (not official), D 1, 2015'), findsOneWidget);
        await tester.ensureVisible(find.text('Adjust position'));
        await tester.tap(find.text('Adjust position'));
        expect(tapped, [_area]);
      });

      testWidgets('what plugins show is still there_$name', (tester) async {
        await pump(
          tester,
          fields: [
            (
              'Weather',
              const FieldBlock(
                'org.example.weather',
                [FieldLine('Wind', '18 kn from 240°')],
                ['GFS, run 18Z'],
                sources: ['GFS · Wed 02:00'],
              ),
            ),
          ],
        );
        expect(find.text('18 kn from 240°'), findsOneWidget);
        expect(y(tester, 'Weather'), greaterThan(y(tester, 'Depth here')));
        expect(y(tester, 'Details'), greaterThan(y(tester, 'GFS · Wed 02:00')));
      });

      testWidgets('large text on a small screen scrolls_$name', (tester) async {
        await pump(
          tester,
          view: const Size(360, 480),
          textScale: 2,
          cell: _cm93,
          areas: const [_area],
          objects: [_buoy(area: 0), _depare],
          onAdjust: (_) {},
        );
        expect(tester.takeException(), isNull);
        final list = find.byType(Scrollable).first;
        await tester.scrollUntilVisible(
          find.text('Details'),
          40,
          scrollable: list,
        );
        await unfold(tester);
        await tester.scrollUntilVisible(
          find.text('CM93 (not official), D 1, 2015'),
          40,
          scrollable: list,
        );
        expect(tester.takeException(), isNull);
      });

      testWidgets('night: no white, folded or unfolded_$name', (tester) async {
        await pump(
          tester,
          mode: ColourModeDto.night,
          cell: _cm93,
          areas: const [_area],
          objects: [_buoy(area: 0), _depare],
          onAdjust: (_) {},
        );
        void check() {
          void colour(Color? c, String what) {
            if (c == null) return;
            expect(c.r >= c.g && c.r >= c.b, isTrue, reason: '$what $c');
            expect(
              [c.r, c.g, c.b].every((v) => v * 255 >= 180),
              isFalse,
              reason: what,
            );
          }

          for (final e in find.byType(RichText).evaluate()) {
            final t = (e.widget as RichText).text;
            colour(t.style?.color, t.toPlainText());
          }
          for (final e in find.byType(Icon).evaluate()) {
            colour((e.widget as Icon).color ?? IconTheme.of(e).color, 'icon');
          }
        }

        check();
        await unfold(tester);
        check();
      });
    }
  }

  test('depths as a person reads them', () {
    expect(depthText(6, 10), '6 to 10 m');
    expect(depthText(1.8, 5.4), '1.8 to 5.4 m');
    expect(depthText(7.5, 7.5), '7.5 m');
    expect(depthText(20, null), 'At least 20 m');
    expect(depthText(-2, 0), 'Dries up to 2 m');
    expect(depthText(-1.2, 2), 'Dries 1.2 m to 2 m deep');
    expect(depthText(-1.2, -1.2), 'Dries 1.2 m');
  });
}
