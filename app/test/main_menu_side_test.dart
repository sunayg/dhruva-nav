// SPDX-License-Identifier: GPL-3.0-or-later

// The menu on a phone on its side: two columns, all in view, and a cue when
// there is more than fits.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/colours.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

Finder _key(String k) => find.byKey(Key(k));
final _routes = _key('menuPlace_routes');
final _tracks = _key('menuPlace_tracks');
final _marks = _key('menuPlace_marks');
final _settings = _key('menuPlace_settings');
final _night = _key('colourChoice_night');
final _cue = _key('moreBelowFade');

/// Auto colours on, as a new install has it: four choices and a line.
class _Auto implements ColoursStore {
  @override
  ColoursState state = const ColoursState();

  @override
  Future<void> save(ColoursState s) async => state = s;
}

void main() {
  late FakeEngineApi api;

  // A phone: no anchor watch here.
  setUp(() => api = FakeEngineApi()..anchorAllowedHere = false);
  tearDown(() => api.close());

  Future<void> open(
    WidgetTester tester,
    Size size, {
    int plugins = 2,
    double textScale = 1,
  }) async {
    api.pluginPanelList = [
      for (var i = 0; i < plugins; i++)
        PluginPanelInfoDto(menu: true, plugin: 'p$i', panel: 'main', title: ''),
    ];
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    final side = size.width > size.height;
    final pad = FakeViewPadding(
      left: side ? 48 : 0,
      top: side ? 24 : 48,
      bottom: 24,
    );
    tester.view.padding = pad;
    tester.view.viewPadding = pad;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(DhruvaApp(api: api, colours: _Auto()));
    await tester.pump(const Duration(milliseconds: 100));
    // The chart's own trouble with very large text is not judged here.
    tester.takeException();
    await tester.tap(_key('menuButton'));
    await tester.pumpAndSettle();
  }

  bool onScreen(WidgetTester tester, Finder f, Size size) {
    final r = tester.getRect(f);
    return f.hitTestable().evaluate().isNotEmpty &&
        r.top >= 24 &&
        r.bottom <= size.height - 24 + 0.1;
  }

  testWidgets('on_its_side_two_columns_all_in_view', (tester) async {
    const size = Size(914, 411);
    await open(tester, size);
    final rows = [
      _routes,
      _tracks,
      _marks,
      _key('menuExtra_p0/main'),
      _key('menuExtra_p1/main'),
      _settings,
    ];
    for (final row in [...rows, _night]) {
      expect(onScreen(tester, row, size), isTrue, reason: '$row');
    }
    // Down the left column, then the right one.
    final at = [for (final r in rows) tester.getTopLeft(r)];
    expect({at[0].dx, at[1].dx, at[2].dx}, hasLength(1));
    expect({at[3].dx, at[4].dx, at[5].dx}, hasLength(1));
    expect(at[3].dx, greaterThan(at[0].dx));
    expect(at[3].dy, at[0].dy);
    for (final r in rows) {
      expect(tester.getSize(r).height, greaterThanOrEqualTo(64));
    }
    // The colours go across both, at the bottom.
    final colours = tester.getRect(_key('menuColourChoices'));
    expect(colours.left, lessThan(at[0].dx + 40));
    expect(colours.right, greaterThan(tester.getRect(_settings).right - 40));
    expect(colours.top, greaterThanOrEqualTo(tester.getRect(_marks).bottom));
    // The title and MOB share the header.
    final title = tester.getRect(_key('sheetTitle'));
    final mob = tester.getRect(_key('mobButton').hitTestable());
    expect(title.center.dy, closeTo(mob.center.dy, 4));
    expect(_cue, findsNothing);
    expect(tester.takeException(), isNull);
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  for (final (size, plugins, scale) in [
    (const Size(640, 360), 2, 1.0),
    (const Size(914, 411), 9, 1.0),
    (const Size(914, 411), 2, 2.0),
  ]) {
    testWidgets(
      'more_than_fits_has_a_cue_${size.width.toInt()}_${plugins}_x$scale',
      (tester) async {
        await open(tester, size, plugins: plugins, textScale: scale);
        expect(_cue, findsOneWidget);
        expect(_key('mobButton').hitTestable(), findsOneWidget);
        await tester.ensureVisible(_night);
        await tester.pumpAndSettle();
        expect(onScreen(tester, _night, size), isTrue);
        expect(tester.takeException(), isNull);
      },
      variant: TargetPlatformVariant.only(TargetPlatform.android),
    );
  }

  testWidgets('upright_one_column', (tester) async {
    await open(tester, const Size(411, 914));
    expect(tester.getTopLeft(_settings).dx, tester.getTopLeft(_routes).dx);
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));
}
