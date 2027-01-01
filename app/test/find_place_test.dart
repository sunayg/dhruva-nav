// SPDX-License-Identifier: GPL-3.0-or-later

// First start: the page "Find a place".

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:dhruva/downloads/find_place_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_scope.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/download_fixtures.dart';
import 'helpers/tap_targets.dart';

final _field = find.byKey(const Key('findPlaceField'));

PlaceDto _place(String name, {String within = ''}) =>
    PlaceDto(name: name, within: within, area: box(10, 54, 10, 54));

/// Answers each query when the test says.
class _SlowApi extends FakeEngineApi {
  final waiting = <String, Completer<List<PlaceDto>>>{};

  @override
  Future<List<PlaceDto>> searchPlaces(String query) =>
      (waiting[query] = Completer()).future;
}

Future<List<PlaceDto?>> _open(
  WidgetTester tester,
  EngineApi api, {
  UiDensity density = UiDensity.comfortable,
  ColourModeDto mode = ColourModeDto.day,
  Size size = const Size(411, 800),
  double text = 1,
  double keyboard = 0,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final results = <PlaceDto?>[];
  await tester.pumpWidget(
    MaterialApp(
      theme: DhruvaTheme.of(mode, density: density),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(
          textScaler: TextScaler.linear(text),
          viewInsets: EdgeInsets.only(bottom: keyboard),
        ),
        child: MobScope(onPress: () {}, child: child!),
      ),
      home: Builder(
        builder: (context) => Scaffold(
          body: TextButton(
            key: const Key('open'),
            onPressed: () async => results.add(await findPlace(context, api)),
            child: const Text('Open'),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.byKey(const Key('open')));
  await tester.pumpAndSettle();
  return results;
}

void main() {
  for (final density in densities) {
    for (final linux in [false, true]) {
      final how = '${density.name}${linux ? ', Linux' : ''}';

      testWidgets('finds a place and gives it back ($how)', (tester) async {
        linuxIf(linux);
        final api = FakeEngineApi()
          ..places = (q) => [_place('Kiel', within: 'Germany'), _place(q)];
        final results = await _open(tester, api, density: density);
        expect(find.text('Find a place'), findsOneWidget);
        expect(find.byKey(const Key('mobButton')), findsOneWidget);
        expect(find.text('Town, sea or country'), findsOneWidget);
        await tester.enterText(_field, ' Kie ');
        await tester.pumpAndSettle();
        expect(api.placeSearches, ['Kie']);
        expect(find.text('Germany'), findsOneWidget);
        expectTargetsAtLeast(tester, floorFor(density), how);
        await tester.tap(find.text('Kiel'));
        await tester.pumpAndSettle();
        expect(results.single!.name, 'Kiel');
        expect(find.text('Find a place'), findsNothing);
        expect(api.downloadCalls, isEmpty, reason: 'offline');
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('over a keyboard on its side, at 200 %, the field, MOB and '
          'a result stay ($how)', (tester) async {
        linuxIf(linux);
        final api = FakeEngineApi()..places = (q) => [_place('Kiel')];
        await _open(
          tester,
          api,
          density: density,
          size: const Size(640, 360),
          text: 2,
          keyboard: 200,
        );
        await tester.showKeyboard(_field);
        await tester.enterText(_field, 'Kiel');
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(_field.hitTestable(), findsOneWidget);
        expect(
          find.byKey(const Key('mobButton')).hitTestable(),
          findsOneWidget,
        );
        expect(find.byKey(const Key('backButton')), findsOneWidget);
        expect(find.byKey(const Key('findPlace_0')), findsOneWidget);
        debugDefaultTargetPlatformOverride = null;
      });
    }

    testWidgets('Back gives nothing (${density.name})', (tester) async {
      final results = await _open(tester, FakeEngineApi(), density: density);
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(results, [null]);
    });

    testWidgets('the newest text wins, and nothing is said before its answer '
        '(${density.name})', (tester) async {
      final api = _SlowApi();
      await _open(tester, api, density: density);
      await tester.enterText(_field, 'Ki');
      await tester.enterText(_field, 'Kiel');
      api.waiting['Kiel']!.complete([_place('Kiel')]);
      await tester.pumpAndSettle();
      api.waiting['Ki']!.complete([_place('Kingston')]);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('findPlace_0')), findsOneWidget);
      expect(find.text('Kingston'), findsNothing);
      await tester.enterText(_field, 'Xyz');
      await tester.pump();
      expect(find.byKey(const Key('nothingFound')), findsNothing);
      api.waiting['Xyz']!.complete(const []);
      await tester.pumpAndSettle();
      expect(
        find.text('Nothing found. Try a town, a sea or a country.'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('findPlace_0')), findsNothing);
    });

    testWidgets('an answer after the page is gone is dropped '
        '(${density.name})', (tester) async {
      final api = _SlowApi();
      await _open(tester, api, density: density);
      await tester.enterText(_field, 'Kiel');
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      api.waiting['Kiel']!.complete([_place('Kiel')]);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });

    testWidgets('Night has no white (${density.name})', (tester) async {
      final api = FakeEngineApi()..places = (q) => [_place('Kiel')];
      await _open(tester, api, density: density, mode: ColourModeDto.night);
      await tester.enterText(_field, 'Kiel');
      await tester.pumpAndSettle();
      expectNoWhite(tester, find.byType(FindPlaceScreen));
    });
  }
}
