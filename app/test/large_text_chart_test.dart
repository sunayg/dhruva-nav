// SPDX-License-Identifier: GPL-3.0-or-later

/// Large text on the chart's buttons, job chips and mark names: the words
/// stay inside, and at normal text nothing changes.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/chart_buttons.dart';
import 'package:dhruva/plugins/job_chips.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

const _id = 'org.example.p';

ChartButtonDto _button(String id, String words) => ChartButtonDto(
  plugin: _id,
  id: id,
  label: [UiCellDto(kind: UiCellKind.text, text: words, fieldIds: const [])],
  level: PluginLevelDto.info,
  opens: null,
  outsideOnly: false,
);

const _long = '5 routes, A arrives';
const _age = 'ECMWF · 8 h old';

void main() {
  Future<void> pump(
    WidgetTester tester,
    Widget child, {
    double scale = 1,
    UiDensity density = UiDensity.compact,
  }) async {
    tester.view.physicalSize = const Size(1400, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day, density: density),
        home: Builder(
          builder: (context) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: TextScaler.linear(scale)),
            child: Material(
              child: Align(alignment: Alignment.bottomLeft, child: child),
            ),
          ),
        ),
      ),
    );
    await tester.pump();
  }

  Finder chip(String id) => find.byKey(Key('chartButton_${_id}_$id'));

  Widget buttons(double width) => ChartButtons(
    buttons: [_button('a', _long), _button('b', 'Wind'), _button('c', _age)],
    width: width,
    cells: (_) => const CellContext(units: PanelUnits()),
    onPress: (_) {},
  );

  for (final density in UiDensity.values) {
    final sizes = DhruvaSizes.forDensity(density);
    testWidgets('normal text keeps the usual width (${density.name})', (
      tester,
    ) async {
      await pump(tester, buttons(1200), density: density);
      for (final id in ['a', 'b', 'c']) {
        expect(tester.getSize(chip(id)).width, sizes.chartButtonWidth);
      }
    });

    testWidgets('large text: one line, inside the button (${density.name})', (
      tester,
    ) async {
      await pump(tester, buttons(1400), scale: 2, density: density);
      expect(tester.takeException(), isNull);
      for (final (id, words) in [('a', _long), ('c', _age)]) {
        final text = find.textContaining(words, findRichText: true);
        final p = tester.renderObject<RenderParagraph>(text);
        expect(p.didExceedMaxLines, isFalse, reason: words);
        final box = tester.getRect(chip(id));
        final inner = tester.getRect(text);
        expect(inner.height, lessThan(2 * 2 * 20), reason: words);
        expect(inner.left, greaterThanOrEqualTo(box.left + sizes.gapSmall));
        expect(inner.right, lessThanOrEqualTo(box.right - sizes.gapSmall));
      }
      expect(
        tester.getSize(chip('b')).width,
        greaterThanOrEqualTo(sizes.chartButtonWidth),
      );
    });

    testWidgets('large text with no room stays inside (${density.name})', (
      tester,
    ) async {
      await pump(tester, buttons(300), scale: 2, density: density);
      expect(tester.takeException(), isNull);
      final box = tester.getRect(chip('a'));
      expect(box.width, lessThanOrEqualTo(300));
      final inner = tester.getRect(
        find.textContaining(_long, findRichText: true),
      );
      expect(inner.left, greaterThanOrEqualTo(box.left + sizes.gapLarge));
      expect(inner.right, lessThanOrEqualTo(box.right - sizes.gapLarge));
    });
  }

  testWidgets('a job chip grows at large text only', (tester) async {
    final job = PluginJobDto(
      plugin: _id,
      state: PluginJobState.running,
      text: 'Fetching the forecast for Friday',
      panel: null,
      fraction: 0.5,
      job: 1,
      showed: false,
    );
    Widget chips() => SizedBox(
      width: 1400,
      height: 700,
      child: JobChips(
        jobs: [job],
        openPanel: null,
        onOpen: (_) {},
        onCancel: (_) {},
        onDismiss: (_) {},
      ),
    );
    final box = find.byKey(const Key('jobChip_$_id'));
    await pump(tester, chips());
    expect(tester.getSize(box).width, DhruvaSizes.compact.jobChipWidth);
    await pump(tester, chips(), scale: 2);
    final words = tester.renderObject<RenderParagraph>(find.text(job.text));
    expect(words.didExceedMaxLines, isFalse);
  });

  testWidgets('a man overboard mark keeps its time when shortened', (
    tester,
  ) async {
    final api = FakeEngineApi();
    addTearDown(api.close);
    WaypointDto mark(String id, String name, double lon) => WaypointDto(
      id: id,
      name: name,
      pos: LatLonDto(lat: 18.92, lon: lon),
      sym: id.startsWith('mob') ? 'mob' : null,
    );
    api.waypoints.addAll([
      mark('mob1', 'MOB 1 02:11', 72.83),
      mark('long', 'A very long name of a mark', 72.93),
    ]);
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(initialChartView: const ChartView(18.92, 72.88, 12), api: api),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('MOB 02:11'), findsOneWidget);
    final p = tester.renderObject<RenderParagraph>(find.text('MOB 02:11'));
    expect(p.didExceedMaxLines, isFalse);
    expect(p.size.width, greaterThanOrEqualTo(p.getMaxIntrinsicWidth(100)));
    // Others keep their whole name and the ellipsis.
    final other = tester.widget<Text>(find.text('A very long name of a mark'));
    expect(other.overflow, TextOverflow.ellipsis);
  });
}
