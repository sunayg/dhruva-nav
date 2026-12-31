// SPDX-License-Identifier: GPL-3.0-or-later

// One text scale (page title, section heading, row, note) and one left
// margin on the app's pages, in both sizes.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_look_panel.dart';
import 'package:dhruva/settings/settings_widgets.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tracks/tracks_screen.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  for (final density in UiDensity.values) {
    final theme = DhruvaTheme.of(ColourModeDto.day, density: density);
    final sizes = DhruvaSizes.forDensity(density);

    test('section_heading_between_title_and_row_${density.name}', () {
      final t = theme.typography.englishLike.merge(theme.textTheme);
      final section = sizes.sectionTitle(t)!;
      expect(section.fontSize, lessThan(sizes.pageTitle(t)!.fontSize!));
      expect(section.fontSize, greaterThan(sizes.rowTitle(t)!.fontSize!));
      expect(section.fontWeight, FontWeight.w800);
    });

    testWidgets('settings_rows_use_row_and_note_${density.name}', (
      tester,
    ) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: theme,
          home: Scaffold(
            body: ListView(
              children: [
                SettingsRow(
                  title: 'Name',
                  line: const Text('Line'),
                  onTap: () {},
                ),
                // As a padded page holds it.
                Padding(
                  padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
                  child: Builder(
                    builder: (context) => settingsSwitchRow(
                      context,
                      Theme.of(context),
                      switchKey: const Key('s'),
                      title: 'Switch',
                      subtitle: 'Under',
                      value: false,
                      onChanged: (_) {},
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      );
      final t = Theme.of(tester.element(find.text('Name'))).textTheme;
      double? size(String words) =>
          DefaultTextStyle.of(tester.element(find.text(words))).style
              .merge(tester.widget<Text>(find.text(words)).style)
              .fontSize;
      for (final title in ['Name', 'Switch']) {
        expect(size(title), sizes.rowTitle(t)!.fontSize, reason: title);
        // One margin.
        expect(tester.getTopLeft(find.text(title)).dx, sizes.pagePad);
      }
      for (final note in ['Line', 'Under']) {
        expect(size(note), sizes.rowDetail(t)!.fontSize, reason: note);
        expect(tester.getTopLeft(find.text(note)).dx, sizes.pagePad);
      }
      // The pressed grey reaches past the text on both sides.
      final ink = tester.widget<InkResponse>(
        find
            .ancestor(
              of: find.text('Switch'),
              matching: find.byWidgetPredicate((w) => w is InkResponse),
            )
            .first,
      );
      final box = tester.renderObject<RenderBox>(find.byWidget(ink));
      final rect = ink.getRectCallback(box)?.call() ?? Offset.zero & box.size;
      expect(rect.left, lessThanOrEqualTo(-sizes.pagePad));
      expect(rect.right, greaterThanOrEqualTo(box.size.width + sizes.pagePad));
    });

    testWidgets('chart_settings_one_scale_${density.name}', (tester) async {
      tester.view.physicalSize = const Size(412, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final api = FakeEngineApi();
      addTearDown(api.close);
      final camera = ValueNotifier(
        MapCamera(
          crs: const Epsg3857(),
          center: const LatLng(10, 70),
          zoom: 10,
          rotation: 0,
          nonRotatedSize: const Size(412, 800),
        ),
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: theme,
          home: Scaffold(
            body: ChartLookPanel(
              api: api,
              camera: camera,
              onBack: () {},
              onClose: () {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      final t = Theme.of(tester.element(find.text('Safety'))).textTheme;
      double? size(String words) =>
          tester.widget<Text>(find.text(words)).style?.fontSize;
      for (final heading in ['Level of detail', 'Depths', 'Preferred charts']) {
        expect(size(heading), sizes.sectionTitle(t)!.fontSize, reason: heading);
        expect(tester.getTopLeft(find.text(heading)).dx, sizes.pagePad);
      }
      for (final row in ['Safety', 'Depth numbers', 'All text']) {
        expect(size(row), sizes.rowTitle(t)!.fontSize, reason: row);
      }
      final unit = find.text('m').first;
      final field = find.byKey(const Key('depthSafetyField'));
      expect(
        tester.getTopLeft(unit).dx - tester.getTopRight(field).dx,
        greaterThanOrEqualTo(sizes.gapSmall),
      );
    });

    testWidgets('page_lists_keep_the_margin_${density.name}', (tester) async {
      tester.view.physicalSize = const Size(412, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final api = FakeEngineApi();
      api.tracks['t'] = const TrackDto(
        id: 't',
        name: 'Afternoon sail',
        points: [],
      );
      addTearDown(api.close);
      await tester.pumpWidget(
        MaterialApp(
          theme: theme,
          home: TracksScreen(
            api: api,
            shownId: null,
            onShow: (_) {},
            onHide: () {},
            onDeleted: (_) {},
            onToggleTrack: () {},
          ),
        ),
      );
      await tester.pumpAndSettle();
      final start = find.byKey(const Key('trackToggleButton'));
      expect(tester.getTopLeft(start).dx, sizes.pagePad);
      expect(tester.getTopLeft(find.text('Afternoon sail')).dx, sizes.pagePad);
      final row = tester.getRect(find.byKey(const Key('trackRow_t')));
      expect(row.left, lessThan(sizes.pagePad));
      expect(row.right, greaterThan(412 - sizes.pagePad));
      // The Back sign stands on the same margin.
      final back = find.descendant(
        of: find.byKey(const Key('backButton')),
        matching: find.byType(Icon),
      );
      expect(tester.getTopLeft(back).dx, sizes.pagePad);
    });
  }
}
