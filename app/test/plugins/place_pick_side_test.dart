// SPDX-License-Identifier: GPL-3.0-or-later

/// Picking a place on a phone on its side: the bar keeps beside the panel,
/// and nothing of either is cut.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/map/chart_screen.dart' show GpsOffBanner;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';
import '../sheet_fixes_test.dart' show loadRoboto;

const _panel = 'main';
const _row = Key('menuExtra_$ringsId/$_panel');
const _bar = Key('placePickBar');
const _pick = Key('panelPosition_to');
const _marks = Key('placePickMarks');
const _cancel = Key('placePickCancel');
const _go = Key('panelButton_go');
final _chartPanel = find.byKey(const Key('chartPanel'));

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? off,
  List<UiHintDto> hints = const [],
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  off: off,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: hints,
  pickRows: const [],
);

/// The phone of the report on its side, its cut-out at either side, and a
/// smaller one.
const _phones = [
  (Size(915, 412), FakeViewPadding(left: 48, top: 24, bottom: 24)),
  (Size(915, 412), FakeViewPadding(top: 24, right: 48, bottom: 24)),
  (Size(640, 360), FakeViewPadding(left: 48, top: 24, bottom: 24)),
  (Size(640, 360), FakeViewPadding(top: 24, right: 48)),
  (Size(640, 360), FakeViewPadding.zero),
];

const _both = TargetPlatformVariant({
  TargetPlatform.android,
  TargetPlatform.linux,
});

void main() {
  setUpAll(loadRoboto);

  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: ringsId,
        panel: _panel,
        title: 'Routing',
      ),
    ];
    api.panels[(ringsId, _panel)] = _node(
      'root',
      UiKindDto.column,
      children: [
        _node('to', UiKindDto.position, label: 'To'),
        _node(
          'go',
          UiKindDto.button,
          label: 'Find route',
          off: 'Pick your boat',
          hints: const [UiHintDto(name: 'pin', value: 'bottom')],
        ),
      ],
    );
    api.fix = const PositionFixDto(
      pos: LatLonDto(lat: 41.448, lon: -71.33),
      timeMs: 0,
      source: FixSourceDto.device,
    );
    for (var i = 1; i < 4; i++) {
      api.waypoints.add(
        WaypointDto(
          id: 'm$i',
          name: 'Fuel dock $i',
          pos: const LatLonDto(lat: 41.449, lon: -71.33),
        ),
      );
    }
  });
  tearDown(() => api.close());

  Future<void> startPick(
    WidgetTester tester,
    Size size,
    FakeViewPadding pad,
    double scale,
    UiSize ui, {
    ValueNotifier<GpsOff?>? gpsOff,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    tester.view.padding = pad;
    tester.view.viewPadding = pad;
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(api: api, initialSize: ui, gpsOff: gpsOff),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(_row));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(_row));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(_pick));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(_pick));
    await tester.pumpAndSettle();
    expect(find.byKey(_bar), findsOneWidget);
  }

  Rect screen(Size size, FakeViewPadding pad) => Rect.fromLTRB(
    pad.left,
    pad.top,
    size.width - pad.right,
    size.height - pad.bottom,
  );

  /// Whole, on the screen, clear of the panel and able to be tapped.
  void clear(WidgetTester tester, Finder f, Rect on, String what) {
    final r = tester.getRect(f);
    final panel = tester.getRect(_chartPanel);
    expect(r.overlaps(panel), isFalse, reason: '$what $r under $panel');
    expect(
      on.inflate(0.5).expandToInclude(r),
      on.inflate(0.5),
      reason: '$what $r off $on',
    );
    expect(f.hitTestable(), findsOneWidget, reason: what);
  }

  void wordsClear(WidgetTester tester) {
    final words = find.descendant(
      of: find.byKey(_bar),
      matching: find.textContaining('the chart or a mark'),
    );
    final r = tester.getRect(words);
    final panel = tester.getRect(_chartPanel);
    expect(r.overlaps(panel), isFalse, reason: 'words $r under $panel');
    final p = tester.renderObject<RenderParagraph>(
      find.descendant(of: words, matching: find.byType(RichText)),
    );
    expect(p.didExceedMaxLines, isFalse);
    // The bar is whole: nothing of it to scroll to.
    final scroll = tester.state<ScrollableState>(
      find.ancestor(of: find.byKey(_bar), matching: find.byType(Scrollable)),
    );
    expect(scroll.position.maxScrollExtent, 0, reason: 'the bar scrolls');
    // MOB stays.
    expect(
      find.byKey(const Key('mobButton')).hitTestable(),
      findsOneWidget,
      reason: 'MOB',
    );
  }

  for (final (size, pad) in _phones) {
    for (final scale in [1.0, 2.0]) {
      for (final ui in [UiSize.compact, UiSize.comfortable]) {
        final what =
            '${size.width.toInt()}x${size.height.toInt()} '
            '${pad.left.toInt()}/${pad.right.toInt()} x$scale ${ui.name}';

        testWidgets('the bar is clear of a low panel, $what', variant: _both, (
          tester,
        ) async {
          await startPick(tester, size, pad, scale, ui);
          final on = screen(size, pad);
          clear(tester, find.byKey(_cancel), on, 'Cancel');
          clear(tester, find.byKey(_marks), on, 'Marks');
          wordsClear(tester);
          // The panel's main button, whole.
          final button = tester.getRect(find.byKey(_go));
          final panel = tester.getRect(_chartPanel);
          expect(
            panel.inflate(0.5).expandToInclude(button),
            panel.inflate(0.5),
            reason: 'Find route $button cut by $panel',
          );
          expect(on.bottom + 0.5, greaterThanOrEqualTo(button.bottom));
          final dynamic e = tester.takeException();
          if (e != null) debugPrint(e.toStringDeep());
          expect(e, isNull);
        });

        testWidgets('the bar is clear of the marks, $what', variant: _both, (
          tester,
        ) async {
          await startPick(tester, size, pad, scale, ui);
          await tester.tap(find.byKey(_marks));
          await tester.pumpAndSettle();
          final on = screen(size, pad);
          clear(tester, find.byKey(_cancel), on, 'Cancel');
          wordsClear(tester);
          final title = tester.renderObject<RenderParagraph>(
            find.descendant(
              of: find.text('To: marks'),
              matching: find.byType(RichText),
            ),
          );
          expect(title.didExceedMaxLines, isFalse, reason: 'title is cut');
          // No word broken in two either.
          expect(
            title.getMinIntrinsicWidth(double.infinity),
            lessThanOrEqualTo(title.size.width + 0.5),
          );
          expect(tester.takeException(), isNull);
          // Back to the chart: still clear.
          await tester.tap(find.byKey(const Key('chartPanelBack')));
          await tester.pumpAndSettle();
          clear(tester, find.byKey(_cancel), on, 'Cancel after Back');
          clear(tester, find.byKey(_marks), on, 'Marks after Back');
        });
      }
    }
  }

  // A panel wide enough for the title beside the buttons, and no wider.
  for (final width in [700.0, 760.0, 800.0, 844.0, 915.0]) {
    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('the list title is whole at ${width.toInt()} ${ui.name}', (
        tester,
      ) async {
        await startPick(
          tester,
          Size(width, 412),
          const FakeViewPadding(top: 24, bottom: 24),
          2,
          ui,
        );
        await tester.tap(find.byKey(_marks));
        await tester.pumpAndSettle();
        final title = tester.renderObject<RenderParagraph>(
          find.descendant(
            of: find.text('To: marks'),
            matching: find.byType(RichText),
          ),
        );
        expect(title.didExceedMaxLines, isFalse, reason: 'title is cut');
        expect(
          title.getMinIntrinsicWidth(double.infinity),
          lessThanOrEqualTo(title.size.width + 0.5),
        );
      });
    }
  }

  testWidgets('a panel that does not reach the bar leaves it whole', (
    tester,
  ) async {
    const size = Size(915, 412);
    const pad = FakeViewPadding(left: 48, top: 24, bottom: 24);
    await startPick(tester, size, pad, 1, UiSize.compact);
    final controller = tester
        .widget<ChartPanel>(find.byType(ChartPanel))
        .controller;
    expect(controller.height, PanelHeight.low);
    expect(tester.getSize(find.byKey(_bar)).width, size.width);
    // Opened: beside it. Low again: whole again.
    await tester.tap(find.byKey(_marks));
    await tester.pumpAndSettle();
    expect(
      tester.getRect(find.byKey(_bar)).right,
      lessThanOrEqualTo(tester.getRect(_chartPanel).left + 0.5),
    );
    await tester.tap(find.byKey(const Key('chartPanelBack')));
    await tester.pumpAndSettle();
    expect(tester.getSize(find.byKey(_bar)).width, size.width);
  });

  // A safety strip up: it stays, and the bar is still clear of the panel.
  for (final (size, scale) in [
    (const Size(915, 412), 1.0),
    (const Size(915, 412), 2.0),
    (const Size(640, 360), 1.0),
    (const Size(640, 360), 2.0),
  ]) {
    testWidgets('a pick under a strip, ${size.width.toInt()} x$scale', (
      tester,
    ) async {
      const pad = FakeViewPadding(top: 24, bottom: 24);
      await startPick(
        tester,
        size,
        pad,
        scale,
        UiSize.comfortable,
        gpsOff: ValueNotifier(GpsOff.locationOff),
      );
      expect(tester.takeException(), isNull);
      expect(find.byType(GpsOffBanner).hitTestable(), findsOneWidget);
      final on = screen(size, pad);
      expect(find.byKey(_cancel).hitTestable(), findsOneWidget);
      expect(find.byKey(_marks).hitTestable(), findsOneWidget);
      final panel = tester.getRect(_chartPanel);
      for (final key in [_cancel, _marks]) {
        final r = tester.getRect(find.byKey(key));
        expect(r.overlaps(panel), isFalse, reason: '$r under $panel');
        expect(r.bottom, lessThanOrEqualTo(on.bottom + 0.5));
      }
    });
  }

  testWidgets('upright the bar has the whole width', (tester) async {
    const size = Size(412, 915);
    await startPick(tester, size, FakeViewPadding.zero, 2, UiSize.comfortable);
    expect(tester.getSize(find.byKey(_bar)).width, size.width);
    await tester.tap(find.byKey(_marks));
    await tester.pumpAndSettle();
    expect(tester.getSize(find.byKey(_bar)).width, size.width);
  });
}
