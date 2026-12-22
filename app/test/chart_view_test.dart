// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #55: the chart and the simulator start from the last viewed place,
// or the whole world on a first run: never one person's home waters.

import 'dart:io';

import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  group('ChartView.parse', () {
    test('round_trip', () {
      const v = ChartView(-33.86, 151.21, 11.5);
      expect(ChartView.parse(v.encode()), v);
    });

    test('missing_or_empty_is_null', () {
      expect(ChartView.parse(null), isNull);
      expect(ChartView.parse(''), isNull);
      expect(ChartView.parse('  \n'), isNull);
    });

    test('bad_values_are_null', () {
      for (final bad in [
        'purple',
        '1,2',
        '1,2,3,4',
        'a,b,c',
        'NaN,0,5',
        '0,Infinity,5',
        '91,0,5', // off the Mercator map
        '0,181,5',
        '0,0,1', // under the minimum zoom
        '0,0,25',
      ]) {
        expect(ChartView.parse(bad), isNull, reason: bad);
      }
    });

    test('spaces_and_a_trailing_newline_are_fine', () {
      expect(ChartView.parse(' 10 , 20 , 6 \n'), const ChartView(10, 20, 6));
    });

    test('the_world_view_is_valid_and_at_sea', () {
      expect(ChartView.parse(ChartView.world.encode()), ChartView.world);
      expect(ChartView.world.zoom, ChartView.minZoom);
    });
  });

  group('saved with the UI prefs', () {
    late Directory dir;
    setUp(() async => dir = await Directory.systemTemp.createTemp('dhruva-cv'));
    tearDown(() => dir.delete(recursive: true));

    test('first_run_has_no_last_view', () async {
      expect((await FileUiPrefsStore.load(dir)).lastView, isNull);
    });

    test('saved_view_comes_back', () async {
      const v = ChartView(50.8, -1.1, 12);
      await FileUiPrefsStore(dir).saveChartView(v);
      expect((await FileUiPrefsStore.load(dir)).lastView, v);
    });

    test('a_bad_saved_value_is_ignored', () async {
      await File('${dir.path}/chart_view').writeAsString('somewhere nice');
      final prefs = await FileUiPrefsStore.load(dir);
      expect(prefs.lastView, isNull);
      expect(prefs.size, UiSize.auto, reason: 'the rest still loads');
    });

    test('an_unreadable_saved_value_is_ignored', () async {
      // A folder where the file should be.
      await Directory('${dir.path}/chart_view').create();
      expect((await FileUiPrefsStore.load(dir)).lastView, isNull);
    });
  });

  group('simStartFromSwitch', () {
    const last = ChartView(50.8, -1.1, 12);

    test('not_asked_for', () {
      expect(simStartFromSwitch(null, last), isNull);
      expect(simStartFromSwitch('', last), isNull);
      expect(simStartFromSwitch('0', last), isNull);
      expect(simStartFromSwitch('yes please', last), isNull);
    });

    test('one_starts_at_the_last_view', () {
      expect(simStartFromSwitch('1', last), (lat: 50.8, lon: -1.1));
      expect(simStartFromSwitch('true', last), (lat: 50.8, lon: -1.1));
    });

    test('one_on_a_first_run_starts_at_the_world_centre', () {
      expect(simStartFromSwitch('1', null), (lat: 0.0, lon: 0.0));
    });

    test('coordinates_set_by_the_user_win', () {
      expect(simStartFromSwitch('-33.86, 151.21', last), (
        lat: -33.86,
        lon: 151.21,
      ));
    });

    test('bad_coordinates_are_not_a_request', () {
      for (final bad in ['91,0', '0,181', '1,2,3', 'a,b', 'NaN,0', '5,']) {
        expect(simStartFromSwitch(bad, last), isNull, reason: bad);
      }
    });
  });
}
