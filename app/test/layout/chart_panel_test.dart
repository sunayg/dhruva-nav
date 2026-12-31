// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/mob/mob_scope.dart';
import 'package:dhruva/widgets/fade_edge.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';

const _bars = 84.0;
const _panel = Key('chartPanel');
const _handle = Key('chartPanelHandle');
const _back = Key('chartPanelBack');
const _close = Key('chartPanelClose');
const _go = Key('go');
const _list = Key('list');

/// The chart page: something behind that counts drags and taps, and the
/// panel over it.
class _Page {
  final panel = ChartPanelController();
  var drags = 0;
  var taps = 0;
  ChartPanelSize? size;

  Widget get widget => MobScope(
    onPress: () {},
    child: Scaffold(
      body: Stack(
        children: [
          Positioned.fill(
            child: Semantics(
              container: true,
              label: 'chart behind',
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: () => taps++,
                onPanUpdate: (_) => drags++,
              ),
            ),
          ),
          ChartPanel(controller: panel, bars: _bars, onSize: (s) => size = s),
        ],
      ),
    ),
  );
}

ChartPanelEntry<T> _long<T>({
  String title = 'Forecast',
  String? summary = '12 kn · 1.2 m',
  Key key = _list,
  PanelHeight start = PanelHeight.half,
  PanelHeight lowest = PanelHeight.low,
  void Function(Rect)? onCovers,
}) => ChartPanelEntry<T>(
  title: title,
  summary: summary,
  start: start,
  lowest: lowest,
  onCovers: onCovers,
  bodyScrolls: true,
  pinned: (_) =>
      FilledButton(key: _go, onPressed: () {}, child: const Text('Go')),
  builder: (_) => ListView.builder(
    key: key,
    itemCount: 60,
    itemBuilder: (_, i) => SizedBox(height: 40, child: Text('row $i')),
  ),
);

Future<_Page> _pump(
  WidgetTester tester,
  Variant v, {
  Size view = phone,
  ChartPanelEntry<Object?>? entry,
}) async {
  final page = _Page();
  addTearDown(page.panel.dispose);
  await pumpPage(tester, v, page.widget, view: view);
  page.panel.open(entry ?? _long<Object?>());
  await tester.pumpAndSettle();
  return page;
}

Future<void> _to(WidgetTester tester, _Page page, PanelHeight h) async {
  page.panel.height = h;
  await tester.pumpAndSettle();
}

Rect _rect(WidgetTester tester) => tester.getRect(find.byKey(_panel));

double _scrolled(WidgetTester tester, Key list) => tester
    .state<ScrollableState>(
      find.descendant(
        of: find.byKey(list, skipOffstage: false),
        matching: find.byType(Scrollable, skipOffstage: false),
        skipOffstage: false,
      ),
    )
    .position
    .pixels;

class _Body extends StatefulWidget {
  const _Body();

  @override
  State<_Body> createState() => _BodyState();
}

class _BodyState extends State<_Body> {
  @override
  Widget build(BuildContext context) => const SizedBox(height: 900);
}

/// A body with its own header, as a plugin panel's.
Widget _own(BuildContext context) {
  final scope = ChartPanelScope.maybeOf(context)!;
  return Column(
    children: [
      ChartPanelHandle(
        child: SizedBox(
          height: 60,
          child: Text(
            'own ${scope.isLow ? 'low' : 'up'} ${scope.canGoBack}',
            key: const Key('ownHeader'),
          ),
        ),
      ),
      Expanded(
        child: Offstage(
          offstage: scope.isLow,
          child: ListView(
            children: [
              ChartPanelContent(
                child: Column(
                  children: [
                    for (var i = 0; i < 2; i++)
                      const SizedBox(height: 40, child: Text('own row')),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    ],
  );
}

void main() {
  eachVariant('pan_behind', (tester, v) async {
    final page = await _pump(tester, v);
    for (final h in PanelHeight.values) {
      await _to(tester, page, h);
      final before = page.drags;
      // Above the panel at every height.
      await tester.dragFrom(const Offset(60, 10), const Offset(150, 0));
      expect(page.drags, greaterThan(before), reason: '$h');
      await tester.tapAt(const Offset(60, 10));
      expect(page.panel.isOpen, isTrue);
    }
    expect(page.taps, 3);
  });

  eachVariant('closed_takes_nothing', (tester, v) async {
    final page = await _pump(tester, v);
    page.panel.close();
    await tester.pumpAndSettle();
    expect(find.byKey(_panel), findsNothing);
    await tester.tapAt(const Offset(180, 600));
    expect(page.taps, 1);
  });

  eachVariant('heights', (tester, v) async {
    final page = await _pump(tester, v);
    final size = page.size!;
    expect(_rect(tester).top, 700 - size.half);
    expect(_rect(tester).bottom, 700);
    await _to(tester, page, PanelHeight.full);
    expect(_rect(tester).top, v.floor == 40 ? 32 : 44);
    await _to(tester, page, PanelHeight.low);
    // The bars stay in view under it.
    expect(_rect(tester).bottom, 700 - _bars);
    expect(_rect(tester).top, 700 - page.size!.low);
  });

  eachVariant('drag_handle', (tester, v) async {
    final page = await _pump(tester, v);
    final handle = find.byKey(_handle);
    await tester.drag(handle, const Offset(0, -600));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
    await tester.drag(handle, const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    final size = page.size!;
    await tester.drag(handle, Offset(0, size.low - size.half));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.half);
    await tester.fling(handle, const Offset(0, -60), 1000);
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
    // The title drags too.
    await tester.drag(find.text('Forecast'), const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    await tester.drag(find.text('Forecast'), const Offset(0, -600));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
    // The body scrolls.
    await tester.drag(find.byKey(_list), const Offset(0, -200));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
    expect(_scrolled(tester, _list), greaterThan(0));
  });

  eachVariant('tap_handle', (tester, v) async {
    final page = await _pump(
      tester,
      v,
      entry: _long<Object?>(start: PanelHeight.low),
    );
    for (final h in [PanelHeight.half, PanelHeight.full, PanelHeight.half]) {
      await tester.tap(find.byKey(_handle));
      await tester.pumpAndSettle();
      expect(page.panel.height, h);
    }
    // A thin strip: the title under it takes the same taps.
    expect(tester.getSize(find.byKey(_handle)).height, v.floor == 40 ? 20 : 24);
    await tester.tap(find.text('Forecast'));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
  });

  eachVariant('screen_reader', (tester, v) async {
    final semantics = tester.ensureSemantics();
    final page = await _pump(tester, v);
    void run(String label) {
      final node = tester.getSemantics(find.byKey(_handle));
      tester.binding.performSemanticsAction(
        SemanticsActionEvent(
          type: SemanticsAction.customAction,
          nodeId: node.id,
          viewId: tester.view.viewId,
          arguments: CustomSemanticsAction.getIdentifier(
            CustomSemanticsAction(label: label),
          ),
        ),
      );
    }

    for (final (label, h) in [
      ('Larger', PanelHeight.full),
      ('Larger', PanelHeight.full),
      ('Smaller', PanelHeight.half),
      ('Smaller', PanelHeight.low),
      ('Smaller', PanelHeight.low),
    ]) {
      run(label);
      await tester.pumpAndSettle();
      expect(page.panel.height, h, reason: label);
    }
    semantics.dispose();
  });

  eachVariant('low_hides_the_body', (tester, v) async {
    final semantics = tester.ensureSemantics();
    final page = await _pump(tester, v);
    expect(find.text('12 kn · 1.2 m'), findsNothing);
    // The header is read out, not only the body.
    expect(find.bySemanticsLabel('Panel size'), findsOneWidget);
    expect(find.bySemanticsLabel('Man overboard: hold 1 s'), findsOneWidget);
    expect(find.byTooltip('Close'), findsOneWidget);
    expect(find.bySemanticsLabel('Forecast'), findsOneWidget);
    // And the chart behind still is.
    expect(find.bySemanticsLabel('chart behind'), findsOneWidget);
    expect(find.bySemanticsLabel('row 0'), findsOneWidget);
    await _to(tester, page, PanelHeight.low);
    expect(find.text('Forecast').hitTestable(), findsOneWidget);
    expect(find.text('12 kn · 1.2 m').hitTestable(), findsOneWidget);
    expect(find.byKey(_go).hitTestable(), findsOneWidget);
    expect(find.text('row 0').hitTestable(), findsNothing);
    expect(find.bySemanticsLabel('row 0'), findsNothing);
    final go = tester.getRect(find.byKey(_go));
    expect(go.bottom, lessThanOrEqualTo(_rect(tester).bottom));
    semantics.dispose();
  });

  eachVariant('low_keeps_the_body', (tester, v) async {
    final page = await _pump(tester, v);
    await tester.drag(find.byKey(_list), const Offset(0, -200));
    await tester.pumpAndSettle();
    final at = _scrolled(tester, _list);
    await _to(tester, page, PanelHeight.low);
    await _to(tester, page, PanelHeight.half);
    expect(_scrolled(tester, _list), at);
  });

  eachVariant('short_content_stops_short', (tester, v) async {
    final page = await _pump(
      tester,
      v,
      entry: ChartPanelEntry<Object?>(
        title: 'Short',
        builder: (_) => const SizedBox(height: 120, child: Text('short')),
      ),
    );
    final size = page.size!;
    expect(size.full, size.half);
    expect(_rect(tester).bottom, 700);
    expect(find.text('short').hitTestable(), findsOneWidget);
    expect(tester.getRect(find.text('short')).bottom, lessThanOrEqualTo(700));
    // Nothing above to go to: a tap goes down, and back up.
    await tester.tap(find.byKey(_handle));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    await tester.tap(find.byKey(_handle));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.half);
    // A small drag that goes nowhere does not change the height.
    await tester.drag(find.byKey(_handle), const Offset(0, -40));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.half);
  });

  eachVariant('replace_completes', (tester, v) async {
    final page = await _pump(tester, v);
    page.panel.close();
    final done = <String>[];
    page.panel.open(_long<int>()).then((r) => done.add('a $r'));
    await tester.pumpAndSettle();
    expect(page.panel.canGoBack, isFalse);
    expect(find.byKey(_back), findsNothing);
    expect(page.panel.back(), isFalse);
    page.panel.open(_long<int>(title: 'B')).then((r) => done.add('b $r'));
    await tester.pumpAndSettle();
    expect(done, ['a null']);
    await tester.drag(find.byKey(_list), const Offset(0, -200));
    await tester.pumpAndSettle();
    final at = _scrolled(tester, _list);
    await _to(tester, page, PanelHeight.full);
    page.panel
        .open(_long<int>(title: 'C', key: const Key('other')), over: true)
        .then((r) => done.add('c $r'));
    await tester.pumpAndSettle();
    expect(page.panel.canGoBack, isTrue);
    expect(page.panel.height, PanelHeight.half);
    expect(done, ['a null']);
    await tester.tap(find.byKey(_back));
    await tester.pumpAndSettle();
    expect(done, ['a null', 'c null']);
    expect(find.text('B'), findsOneWidget);
    expect(page.panel.height, PanelHeight.full);
    expect(_scrolled(tester, _list), at);
    await tester.tap(find.byKey(_close));
    await tester.pumpAndSettle();
    expect(done, ['a null', 'c null', 'b null']);
    expect(page.panel.isOpen, isFalse);
  });

  eachVariant('back_before_it_is_built', (tester, v) async {
    final page = await _pump(tester, v);
    page.panel.open(_long<Object?>(title: 'B'), over: true);
    expect(page.panel.back(), isTrue);
    await tester.pumpAndSettle();
    expect(find.text('Forecast'), findsOneWidget);
    expect(page.panel.canGoBack, isFalse);
  });

  eachVariant('pop_from_inside', (tester, v) async {
    final page = await _pump(tester, v);
    final got = <int?>[];
    page.panel
        .open(
          ChartPanelEntry<int>(
            title: 'Pick',
            builder: (sheet) => TextButton(
              onPressed: () => Navigator.of(sheet).pop(3),
              child: const Text('three'),
            ),
          ),
        )
        .then(got.add);
    await tester.pumpAndSettle();
    await tester.tap(find.text('three'));
    await tester.pumpAndSettle();
    expect(got, [3]);
    expect(page.panel.isOpen, isFalse);
    expect(find.byKey(_panel), findsNothing);
  });

  eachVariant('pinned_pops_the_panel_not_the_page', (tester, v) async {
    final page = await _pump(
      tester,
      v,
      entry: ChartPanelEntry<Object?>(
        builder: (_) => const Text('body'),
        pinned: (c) => TextButton(
          onPressed: () => Navigator.of(c).pop(),
          child: const Text('done'),
        ),
      ),
    );
    await tester.tap(find.text('done'));
    await tester.pumpAndSettle();
    expect(page.panel.isOpen, isFalse);
  });

  eachVariant('close_from_any_state', (tester, v) async {
    final page = await _pump(tester, v);
    var done = 0;
    // During a drag.
    page.panel.open(_long<Object?>()).then((_) => done++);
    await tester.pumpAndSettle();
    final finger = await tester.startGesture(
      tester.getCenter(find.byKey(_handle)),
    );
    await finger.moveBy(const Offset(0, -100));
    await tester.pump();
    page.panel.close();
    page.panel.close();
    await tester.pumpAndSettle();
    await finger.moveBy(const Offset(0, -100));
    await finger.up();
    await tester.pumpAndSettle();
    expect(done, 1);
    expect(find.byKey(_panel), findsNothing);
    // During a build.
    page.panel.open(
      ChartPanelEntry<Object?>(
        builder: (_) {
          page.panel.close();
          return const SizedBox();
        },
      ),
    );
    await tester.pumpAndSettle();
    expect(page.panel.isOpen, isFalse);
    expect(find.byKey(_panel), findsNothing);
    // And it opens again.
    page.panel.open(_long<Object?>());
    await tester.pumpAndSettle();
    expect(find.text('row 0'), findsOneWidget);
  });

  eachVariant('pick_holds_it_low', (tester, v) async {
    final page = await _pump(tester, v);
    await _to(tester, page, PanelHeight.full);
    page.panel.holdLow();
    page.panel.holdLow();
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    expect(_rect(tester).bottom, 700 - _bars);
    page.panel.release();
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
    // A height the person chose during the pick stays.
    page.panel.holdLow();
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(_handle));
    await tester.pumpAndSettle();
    page.panel.release();
    expect(page.panel.height, PanelHeight.half);
  });

  eachVariant('a_pull_down_on_a_held_panel_keeps_its_height', (
    tester,
    v,
  ) async {
    final page = await _pump(tester, v);
    await _to(tester, page, PanelHeight.full);
    page.panel.holdLow();
    await tester.pumpAndSettle();
    await tester.drag(find.byKey(_handle), const Offset(0, 40));
    await tester.pumpAndSettle();
    await _to(tester, page, PanelHeight.low);
    page.panel.release();
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.full);
  });

  eachVariant('lowest_holds', (tester, v) async {
    final page = await _pump(
      tester,
      v,
      entry: _long<Object?>(lowest: PanelHeight.half),
    );
    await tester.drag(find.byKey(_handle), const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.half);
    await _to(tester, page, PanelHeight.low);
    expect(page.panel.height, PanelHeight.half);
    page.panel.holdLow();
    expect(page.panel.height, PanelHeight.half);
    await tester.tap(find.byKey(_handle));
    await tester.tap(find.byKey(_handle));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.half);
  });

  eachVariant('own_header', (tester, v) async {
    final page = await _pump(
      tester,
      v,
      entry: const ChartPanelEntry<Object?>(
        ownHeader: true,
        bodyScrolls: true,
        builder: _own,
      ),
    );
    expect(find.byKey(_close), findsNothing);
    expect(find.text('own up false'), findsOneWidget);
    // Short content, from the list's ChartPanelContent.
    final size = page.size!;
    expect(size.full, size.half);
    expect(size.half, lessThan(350));
    await tester.drag(find.byKey(const Key('ownHeader')), const Offset(0, 500));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    expect(find.text('own low false'), findsOneWidget);
    expect(find.text('own row').hitTestable(), findsNothing);
    expect(_rect(tester).height, (v.floor == 40 ? 20 : 24) + 60);
  });

  eachVariant('turned', (tester, v) async {
    final page = await _pump(
      tester,
      v,
      view: const Size(411, 731),
      entry: ChartPanelEntry<Object?>(
        title: 'Turn',
        builder: (_) => const _Body(),
      ),
    );
    await _to(tester, page, PanelHeight.full);
    final state = tester.state(find.byType(_Body));
    for (final view in const [Size(731, 411), Size(411, 731)]) {
      tester.view.physicalSize = view;
      await tester.pumpAndSettle();
      expect(tester.state(find.byType(_Body)), same(state));
      expect(page.panel.height, PanelHeight.full);
      expect(_rect(tester).right, view.width);
      expect(_rect(tester).bottom, view.height);
      expect(page.size!.side, view.width > view.height);
    }
  });

  eachVariant('on_its_side', (tester, v) async {
    final page = await _pump(tester, v, view: const Size(731, 411));
    final width = page.size!.width;
    expect(_rect(tester), Rect.fromLTRB(731 - width, 0, 731, 411));
    // The grip is down the left edge.
    final grip = tester.getRect(find.byKey(_handle));
    expect(grip.left, closeTo(731 - width, 2));
    expect(grip.height, greaterThan(300));
    expect(grip.width, v.floor);
    // A tap goes to the card and back.
    await tester.tap(find.byKey(_handle));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    expect(_rect(tester).bottom, 411 - _bars);
    expect(_rect(tester).width, width);
    expect(_rect(tester).top, 411 - page.size!.low);
    await tester.tap(find.byKey(_handle));
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.half);
    // Swiped towards its edge it goes to the card, and back.
    await tester.fling(find.byKey(_handle), const Offset(80, 0), 1000);
    await tester.pumpAndSettle();
    expect(page.panel.height, PanelHeight.low);
    await tester.fling(find.byKey(_handle), const Offset(-80, 0), 1000);
    await tester.pumpAndSettle();
    expect(page.panel.height, isNot(PanelHeight.low));
  });

  eachVariant('says_what_it_covers', (tester, v) async {
    Rect? covers;
    final page = await _pump(
      tester,
      v,
      entry: _long<Object?>(onCovers: (r) => covers = r),
    );
    expect(covers, _rect(tester));
    await _to(tester, page, PanelHeight.full);
    expect(covers, _rect(tester));
  });

  eachVariant('fade_while_more_is_below', (tester, v) async {
    await _pump(tester, v);
    const more = Key('moreBelow');
    expect(find.byType(FadeEdge), findsOneWidget);
    expect(find.byKey(more), findsOneWidget);
    await tester.drag(find.byKey(_list), const Offset(0, -5000));
    await tester.pumpAndSettle();
    expect(find.byKey(more), findsNothing);
  });

  eachVariant('sizes', (tester, v) async {
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    for (final view in const [Size(360, 592), Size(592, 320)]) {
      for (final scale in [1.0, 2.0]) {
        for (final safe in [0.0, 48.0]) {
          final at = '$view ×$scale safe $safe';
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          tester.view.padding = FakeViewPadding(bottom: safe, right: safe);
          await tester.pumpWidget(const SizedBox());
          final page = await _pump(
            tester,
            v,
            view: view,
            entry: _long<Object?>(title: 'A long title for a forecast'),
          );
          page.panel.open(
            _long<Object?>(title: 'A long title for a forecast'),
            over: true,
          );
          await tester.pumpAndSettle();
          for (final h in PanelHeight.values) {
            await _to(tester, page, h);
            final panel = _rect(tester);
            expect(panel.right, lessThanOrEqualTo(view.width - safe));
            for (final key in [_back, _close, const Key('mobButton')]) {
              final r = tester.getRect(find.byKey(key));
              expect(r.shortestSide, greaterThanOrEqualTo(v.floor));
              expect(panel.expandToInclude(r), panel, reason: '$at $h $key');
            }
            final mob = tester.getRect(find.byKey(const Key('mobButton')));
            final title = tester.getRect(find.byKey(const Key('sheetTitle')));
            expect(title.overlaps(mob), isFalse, reason: '$at $h');
            expect(
              tester.getRect(find.byKey(_close)).overlaps(mob),
              isFalse,
              reason: '$at $h',
            );
          }
        }
      }
    }
    tester.view.resetPadding();
  });

  eachVariant('night', (tester, v) async {
    final page = await _pump(tester, v);
    page.panel.open(_long<Object?>(), over: true);
    await tester.pumpAndSettle();
    for (final view in const [phone, Size(700, 360)]) {
      tester.view.physicalSize = view;
      for (final h in PanelHeight.values) {
        await _to(tester, page, h);
        await expectNoWhite(tester, v);
      }
    }
  });

  eachVariant('reduced_motion', (tester, v) async {
    tester.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);
    final page = await _pump(tester, v);
    page.panel.height = PanelHeight.full;
    await tester.pump();
    expect(_rect(tester).top, 700 - page.size!.full);
  });
}
