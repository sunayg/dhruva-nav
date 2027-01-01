// SPDX-License-Identifier: GPL-3.0-or-later

// First start: the card "Where do you sail?" / "No charts yet".

import 'package:flutter/foundation.dart';
import 'package:dhruva/downloads/area_offer.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/first_charts_card.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/download_fixtures.dart';
import 'helpers/tap_targets.dart';

ChartRegion _region(String sourceId, String packId) =>
    regionsOf(fixtureSources(osmPlanningOnly: false)).firstWhere(
      (r) => r.forms.any((f) => f.source.id == sourceId && f.pack.id == packId),
    );

final _california = _region('noaa-enc', 'california');
final _baltic = _region('osm-kap', 'baltic-kap');

DownloadJobDto _job(
  JobPhaseDto phase, {
  num done = 3,
  PauseWhyDto? why,
  String? failedWhy,
}) => DownloadJobDto(
  id: 'job1',
  sourceId: 'noaa-enc',
  packId: 'california',
  name: 'California',
  phase: phase,
  pauseWhy: why,
  failedWhy: failedWhy,
  doneBytes: mb(done),
  totalBytes: mb(6),
  isUpdate: false,
  waitingForScan: false,
  onlyUnpackLeft: false,
  keptAfterCancel: false,
);

final _states = <String, FirstCharts>{
  'ask': const AskPlace(),
  'offer': OfferArea(_california),
  'running': OfferArea(_california, job: _job(JobPhaseDto.downloading)),
  'offline': OfferArea(_california, offline: true),
  'failed': OfferArea(
    _california,
    job: _job(JobPhaseDto.failed, failedWhy: 'The file is broken.'),
  ),
  'none': const NoArea(),
};

const _buttons = {
  'ask': ['firstChartsPlace'],
  'offer': ['firstChartsDownload', 'firstChartsAll'],
  'running': ['firstChartsCancel'],
  'offline': ['firstChartsRetry', 'firstChartsFiles'],
  'failed': ['firstChartsDownload', 'firstChartsAll'],
  'none': ['firstChartsFiles', 'firstChartsAll'],
};

final _taps = <String>[];

Future<void> _pump(
  WidgetTester tester,
  FirstCharts state, {
  UiDensity density = UiDensity.comfortable,
  ColourModeDto mode = ColourModeDto.day,
  double width = 411,
  double maxHeight = 700,
  double text = 1,
}) async {
  _taps.clear();
  tester.view.physicalSize = Size(width, 800);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      theme: DhruvaTheme.of(mode, density: density),
      home: MediaQuery(
        data: MediaQueryData(
          size: Size(width, 800),
          textScaler: TextScaler.linear(text),
        ),
        child: Scaffold(
          body: Align(
            alignment: Alignment.topCenter,
            child: FirstChartsCard(
              state: state,
              maxHeight: maxHeight,
              onClose: () => _taps.add('close'),
              onFindPlace: () => _taps.add('place'),
              onDownload: () => _taps.add('download'),
              onCancel: () => _taps.add('cancel'),
              onAllAreas: () => _taps.add('all'),
              onAddFiles: () => _taps.add('files'),
            ),
          ),
        ),
      ),
    ),
  );
}

Future<void> _tap(WidgetTester tester, String key) async {
  await tester.ensureVisible(find.byKey(Key(key)));
  await tester.pump();
  await tester.tap(find.byKey(Key(key)));
  await tester.pump();
}

void main() {
  for (final density in densities) {
    for (final linux in [false, true]) {
      final how = '${density.name}${linux ? ', Linux' : ''}';

      testWidgets('every state fits at every width and text size ($how)', (
        tester,
      ) async {
        linuxIf(linux);
        for (final text in [1.0, 2.0]) {
          for (final width in [320.0, 360.0, 411.0, 600.0, 860.0]) {
            for (final MapEntry(key: name, value: state) in _states.entries) {
              for (final height in [220.0, 700.0]) {
                await _pump(
                  tester,
                  state,
                  density: density,
                  width: width,
                  maxHeight: height,
                  text: text,
                );
                final where = '$name $width x$text $height';
                expect(tester.takeException(), isNull, reason: where);
                final card = tester.getRect(
                  find.byKey(const Key('firstChartsCard')),
                );
                expect(card.height, lessThanOrEqualTo(height), reason: where);
                expect(card.left, greaterThanOrEqualTo(0), reason: where);
                expect(card.right, lessThanOrEqualTo(width), reason: where);
                for (final key in ['firstChartsClose', ..._buttons[name]!]) {
                  final button = find.byKey(Key(key));
                  await tester.ensureVisible(button);
                  await tester.pump();
                  expect(button.hitTestable(), findsOneWidget, reason: where);
                  final size = tester.getSize(button);
                  expect(
                    size.height,
                    greaterThanOrEqualTo(floorFor(density)),
                    reason: '$where $key',
                  );
                  expect(
                    size.width,
                    greaterThanOrEqualTo(floorFor(density)),
                    reason: '$where $key',
                  );
                }
              }
            }
          }
        }
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('Night has no white ($how)', (tester) async {
        linuxIf(linux);
        for (final state in _states.values) {
          await _pump(
            tester,
            state,
            density: density,
            mode: ColourModeDto.night,
          );
          expectNoWhite(tester, find.byKey(const Key('firstChartsCard')));
        }
        debugDefaultTargetPlatformOverride = null;
      });
    }

    testWidgets('where do you sail (${density.name})', (tester) async {
      await _pump(tester, const AskPlace(), density: density);
      expect(find.text('Where do you sail?'), findsOneWidget);
      expect(find.text('Charts are offered for that place.'), findsOneWidget);
      expect(find.text('Town, sea or country'), findsOneWidget);
      await _tap(tester, 'firstChartsPlace');
      await _tap(tester, 'firstChartsClose');
      expect(_taps, ['place', 'close']);
    });

    testWidgets('the offer (${density.name})', (tester) async {
      await _pump(tester, OfferArea(_california), density: density);
      expect(find.text('No charts yet'), findsOneWidget);
      expect(find.text('California'), findsOneWidget);
      expect(find.text('Official, NOAA · 50 MB'), findsOneWidget);
      await _tap(tester, 'firstChartsDownload');
      await _tap(tester, 'firstChartsAll');
      expect(_taps, ['download', 'all']);
      // Not official says so as the Get charts list does; the size is the
      // one this Download gets.
      await _pump(tester, OfferArea(_baltic), density: density);
      expect(find.text('OpenSeaMap · 815 MB'), findsOneWidget);
    });

    testWidgets('while the engine is asked, Download is off '
        '(${density.name})', (tester) async {
      await _pump(tester, OfferArea(_california, busy: true), density: density);
      await _tap(tester, 'firstChartsDownload');
      expect(_taps, isEmpty);
    });

    testWidgets('the download runs (${density.name})', (tester) async {
      await _pump(
        tester,
        OfferArea(_california, job: _job(JobPhaseDto.downloading)),
        density: density,
      );
      expect(find.text('3 of 6 MB'), findsOneWidget);
      expect(
        tester
            .widget<LinearProgressIndicator>(
              find.byType(LinearProgressIndicator),
            )
            .value,
        0.5,
      );
      expect(find.byKey(const Key('firstChartsDownload')), findsNothing);
      // With data on disk, Cancel asks first, as the Download page does.
      await _tap(tester, 'firstChartsCancel');
      expect(find.text('Remove the download?'), findsOneWidget);
      await tester.tap(find.byKey(const Key('keepButton')));
      await tester.pumpAndSettle();
      expect(_taps, isEmpty);
      await _tap(tester, 'firstChartsCancel');
      await tester.tap(find.byKey(const Key('discardConfirmButton')));
      await tester.pumpAndSettle();
      expect(_taps, ['cancel']);
    });

    testWidgets('a job with nothing on disk is cancelled at once; too late '
        'has no Cancel (${density.name})', (tester) async {
      await _pump(
        tester,
        OfferArea(_california, job: _job(JobPhaseDto.queued, done: 0)),
        density: density,
      );
      expect(find.text('Waiting'), findsOneWidget);
      await _tap(tester, 'firstChartsCancel');
      expect(_taps, ['cancel']);
      for (final phase in [JobPhaseDto.committing, JobPhaseDto.done]) {
        await _pump(
          tester,
          OfferArea(_california, job: _job(phase)),
          density: density,
        );
        expect(find.byKey(const Key('firstChartsCancel')), findsNothing);
        expect(find.byKey(const Key('firstChartsDownload')), findsNothing);
      }
    });

    testWidgets('no internet (${density.name})', (tester) async {
      for (final state in [
        OfferArea(_california, offline: true),
        OfferArea(
          _california,
          offline: true,
          job: _job(JobPhaseDto.paused, why: PauseWhyDto.noInternet),
        ),
      ]) {
        await _pump(tester, state, density: density);
        expect(
          find.text(
            'No internet. You need it only to get charts, not to use them.',
          ),
          findsOneWidget,
        );
        expect(find.text('Try again'), findsOneWidget);
        expect(find.text('Add files'), findsOneWidget);
        await _tap(tester, 'firstChartsRetry');
        await _tap(tester, 'firstChartsFiles');
        expect(_taps, ['download', 'files']);
      }
    });

    testWidgets('a failure is said (${density.name})', (tester) async {
      await _pump(tester, _states['failed']!, density: density);
      expect(find.text('The file is broken.'), findsOneWidget);
      await _tap(tester, 'firstChartsDownload');
      expect(_taps, ['download']);
    });

    testWidgets('no area here (${density.name})', (tester) async {
      await _pump(tester, const NoArea(), density: density);
      expect(find.text('No charts to download here.'), findsOneWidget);
      await _tap(tester, 'firstChartsFiles');
      await _tap(tester, 'firstChartsAll');
      expect(_taps, ['files', 'all']);
    });

    testWidgets('no room for its buttons: away (${density.name})', (
      tester,
    ) async {
      await _pump(tester, const AskPlace(), density: density, maxHeight: 60);
      expect(find.byKey(const Key('firstChartsCard')), findsNothing);
    });
  }
}
