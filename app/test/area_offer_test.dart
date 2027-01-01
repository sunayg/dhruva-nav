// SPDX-License-Identifier: GPL-3.0-or-later

// First start: which area is offered for a place, and what the card's
// controller does with the engine.

import 'dart:async';

import 'package:dhruva/downloads/area_offer.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

import 'fakes/download_fixtures.dart';

const _kiel = LatLng(54.3, 10.2);
const _la = LatLng(33.7, -118.3);

SourceDto _src(
  String id,
  List<PackDto> packs, {
  bool official = false,
  bool planningOnly = false,
}) => source(
  id,
  id,
  SourceFormatDto.kap,
  packs,
  publisher: id,
  official: official,
  planningOnly: planningOnly,
);

PackDto _pack(String id, double w, double s, double e, double n) =>
    pack(id, id, size: 6, bbox: box(w, s, e, n));

String? _offered(List<SourceDto> sources, LatLng p) =>
    areaFor(regionsOf(sources), p)?.title;

DownloadJobDto _job(
  JobPhaseDto phase, {
  String id = 'job1',
  String packId = 'baltic-kap',
  num done = 3,
  PauseWhyDto? why,
  String? failedWhy,
}) => DownloadJobDto(
  id: id,
  sourceId: 'osm-kap',
  packId: packId,
  name: 'OpenSeaMap Baltic',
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

class _Rig {
  _Rig() {
    api.sources = fixtureSources(osmPlanningOnly: false);
    api.nextCheck = check();
    downloads = DownloadsController(api: api);
    offer = AreaOfferController(
      api: api,
      downloads: downloads,
      network: network,
      onDownloadPage: (r) => pages.add(r.title),
      onDone: done.add,
    );
    offer.addListener(() => notified++);
  }

  final api = FakeEngineApi();
  final network = FakeNetworkState();
  late final DownloadsController downloads;
  late final AreaOfferController offer;
  final pages = <String>[];
  final done = <DownloadJobDto>[];
  int notified = 0;

  Future<void> start([LatLng? at = _kiel]) async {
    offer.setPlace(at);
    await offer.load();
  }

  OfferArea get area => offer.state! as OfferArea;

  /// The calls that go to the network or start something.
  List<String> get asked => [
    for (final c in api.downloadCalls)
      if (c.startsWith('checkPack') ||
          c.startsWith('download') && c != 'downloads' ||
          c.startsWith('resume') ||
          c.startsWith('refresh') ||
          c.startsWith('cancel'))
        c,
  ];
}

Future<void> _settle() => Future<void>.delayed(Duration.zero);

void main() {
  group('areaFor', () {
    test('official before a smaller unofficial one', () {
      expect(
        _offered([
          _src('a', [_pack('small', 9, 53, 11, 55)]),
          _src('b', [_pack('big', 0, 40, 30, 60)], official: true),
        ], _kiel),
        'big',
      );
    });

    test('the smallest of the official ones', () {
      expect(
        _offered([
          _src('b', [
            _pack('big', 0, 40, 30, 60),
            _pack('small', 9, 53, 11, 55),
          ], official: true),
        ], _kiel),
        'small',
      );
    });

    test('never the world, never planning only, never a box elsewhere', () {
      expect(
        _offered([
          _src('w', [_pack('world', -180, -80, 180, 80)], official: true),
          _src('p', [_pack('plan', 9, 53, 11, 55)], planningOnly: true),
          _src('o', [
            _pack('far', 40, 0, 41, 1),
            pack('nobox', 'nobox', size: 1),
          ]),
        ], _kiel),
        isNull,
      );
    });

    test('a box across the date line', () {
      final all = [
        _src('a', [
          _pack('fiji', 170, -20, -170, -10),
          _pack('pacific', 100, -60, -100, 10),
        ]),
      ];
      expect(_offered(all, const LatLng(-15, 179)), 'fiji');
      expect(_offered(all, const LatLng(-15, -179)), 'fiji');
      expect(_offered(all, const LatLng(-15, 181)), 'fiji');
      expect(_offered(all, const LatLng(-15, 150)), 'pacific');
      expect(_offered(all, const LatLng(-15, 0)), isNull);
    });

    test('the middle of a place, also across the date line', () {
      expect(placeCentre(box(10, 50, 20, 60)), const LatLng(55, 15));
      expect(placeCentre(box(170, -20, -170, -10)).longitude.abs(), 180);
      expect(placeCentre(box(175, 0, -165, 2)), const LatLng(1, -175));
    });
  });

  group('controller', () {
    test('no place asks; a place offers; nowhere says none', () async {
      final rig = _Rig();
      expect(rig.offer.state, isA<AskPlace>());
      await rig.start(null);
      expect(rig.offer.state, isA<AskPlace>());
      rig.offer.setPlace(_kiel);
      expect(rig.area.region.title, 'Baltic');
      expect(rig.area.job, isNull);
      expect(rig.area.offline, isFalse);
      rig.offer.setPlace(const LatLng(0, 60));
      expect(rig.offer.state, isA<NoArea>());
      expect(rig.asked, isEmpty, reason: 'no network before Download');
    });

    test('nothing to say until the list is read', () async {
      final rig = _Rig()..offer.setPlace(_kiel);
      expect(rig.offer.state, isNull);
      await rig.offer.load();
      expect(rig.offer.state, isA<OfferArea>());
    });

    test('an unreadable list offers nothing, and is read again', () async {
      final rig = _Rig();
      rig.api.downloadErrors['chartSources'] = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'no list',
      );
      await rig.start();
      expect(rig.offer.state, isA<NoArea>());
      rig.api.downloadErrors.clear();
      await rig.offer.load();
      expect(rig.offer.state, isA<OfferArea>());
    });

    test('two quick taps start one job', () async {
      final rig = _Rig();
      await rig.start();
      final a = rig.offer.download();
      final b = rig.offer.download();
      expect(rig.area.busy, isTrue);
      await Future.wait([a, b]);
      // The engine has not reported the job yet.
      await rig.offer.download();
      expect(rig.asked, [
        'checkPack osm-kap baltic-kap',
        'downloadPack osm-kap baltic-kap metered=false',
      ]);
      expect(rig.area.busy, isTrue);
      rig.api.emitDownload(_job(JobPhaseDto.downloading));
      await _settle();
      expect(rig.area.busy, isFalse);
      expect(rig.area.job!.id, 'job1');
      expect(rig.pages, isEmpty);
    });

    test('offline says so, and Try again works', () async {
      final rig = _Rig();
      await rig.start();
      rig.api.downloadErrors['checkPack'] = const BridgeError(
        kind: BridgeErrorKind.noInternet,
        message: 'offline',
      );
      await rig.offer.download();
      expect(rig.area.offline, isTrue);
      expect(rig.area.busy, isFalse);
      expect(rig.pages, isEmpty);
      expect(rig.asked, ['checkPack osm-kap baltic-kap']);
      rig.api.downloadErrors.clear();
      await rig.offer.download();
      expect(rig.area.offline, isFalse);
      expect(rig.asked.last, 'downloadPack osm-kap baltic-kap metered=false');
    });

    test('offline at the start itself says so too', () async {
      final rig = _Rig();
      await rig.start();
      rig.api.downloadErrors['downloadPack'] = const BridgeError(
        kind: BridgeErrorKind.noInternet,
        message: 'offline',
      );
      await rig.offer.download();
      expect(rig.area.offline, isTrue);
      expect(rig.pages, isEmpty);
    });

    test('on mobile data the page is asked for, with no call at all', () async {
      final rig = _Rig()..network.set(true);
      await rig.start();
      await rig.offer.download();
      expect(rig.pages, ['Baltic']);
      expect(rig.asked, isEmpty);
    });

    test('mobile data that comes up during the check starts nothing', () async {
      final rig = _Rig();
      await rig.start();
      final hold = Completer<void>();
      rig.api.checkPackHold = hold.future;
      final tap = rig.offer.download();
      await _settle();
      rig.network.set(true);
      hold.complete();
      await tap;
      expect(rig.pages, ['Baltic']);
      expect(rig.asked, ['checkPack osm-kap baltic-kap']);
    });

    test('no room, or charts to replace, asks for the page', () async {
      for (final answer in [
        check(fits: false),
        check(replaces: 'OpenSeaMap Baltic'),
      ]) {
        final rig = _Rig()..api.nextCheck = answer;
        await rig.start();
        await rig.offer.download();
        expect(rig.pages, ['Baltic']);
        expect(rig.asked, ['checkPack osm-kap baltic-kap']);
        expect(rig.area.busy, isFalse);
      }
    });

    test('any other answer asks for the page', () async {
      for (final call in ['checkPack', 'downloadPack']) {
        for (final kind in [
          BridgeErrorKind.unreachable,
          BridgeErrorKind.serverError,
          BridgeErrorKind.replaceNeeded,
          BridgeErrorKind.busy,
        ]) {
          final rig = _Rig();
          await rig.start();
          rig.api.downloadErrors[call] = BridgeError(kind: kind, message: 'x');
          await rig.offer.download();
          expect(rig.pages, ['Baltic'], reason: '$call $kind');
          expect(rig.area.offline, isFalse);
          expect(rig.area.busy, isFalse);
        }
      }
    });

    test('a job that runs already shows, in either format', () async {
      final rig = _Rig();
      rig.api.jobs = [
        _job(JobPhaseDto.downloading, packId: 'europa1-kap', id: 'other'),
        _job(JobPhaseDto.downloading),
      ];
      await rig.start();
      expect(rig.area.job!.id, 'job1');
      await rig.offer.download();
      expect(rig.asked, isEmpty);
      expect(rig.pages, isEmpty);
    });

    test('Cancel cancels the job and the offer comes back', () async {
      final rig = _Rig()..api.jobs = [_job(JobPhaseDto.downloading)];
      await rig.start();
      await rig.offer.cancel();
      expect(rig.asked, ['cancelDownload job1']);
      expect(rig.area.job, isNull);
      // And it can be asked for again.
      await rig.offer.download();
      expect(rig.asked.last, 'downloadPack osm-kap baltic-kap metered=false');
    });

    test('Cancel that the engine refuses asks for the page', () async {
      final rig = _Rig()..api.jobs = [_job(JobPhaseDto.downloading)];
      await rig.start();
      rig.api.downloadErrors['cancelDownload'] = const BridgeError(
        kind: BridgeErrorKind.busy,
        message: 'x',
      );
      await rig.offer.cancel();
      expect(rig.pages, ['Baltic']);
      expect(rig.area.job, isNotNull);
    });

    test('a failure while it runs stays on the offer', () async {
      final rig = _Rig();
      await rig.start();
      await rig.offer.download();
      rig.api.emitDownload(_job(JobPhaseDto.downloading));
      rig.api.emitDownload(
        _job(JobPhaseDto.failed, failedWhy: 'The file is broken.'),
      );
      await _settle();
      expect(rig.area.job!.failedWhy, 'The file is broken.');
      expect(rig.done, isEmpty);
      // What to do about it is on the page.
      await rig.offer.download();
      expect(rig.pages, ['Baltic']);
    });

    test('a lost connection is offline, and Try again resumes', () async {
      final rig = _Rig()
        ..api.jobs = [_job(JobPhaseDto.paused, why: PauseWhyDto.noInternet)];
      await rig.start();
      expect(rig.area.offline, isTrue);
      await rig.offer.download();
      expect(rig.asked, ['resumeDownload job1 metered=false']);
      rig.network.set(true);
      await rig.offer.download();
      expect(rig.pages, ['Baltic']);
      expect(rig.asked, hasLength(1));
    });

    test('done is told once, and stays shown until the card goes', () async {
      final rig = _Rig();
      await rig.start();
      await rig.offer.download();
      rig.api.emitDownload(_job(JobPhaseDto.downloading));
      rig.api.emitDownload(_job(JobPhaseDto.done, done: 6));
      rig.api.emitDownload(_job(JobPhaseDto.done, done: 6));
      await _settle();
      expect(rig.done.map((j) => j.id), ['job1']);
      expect(rig.area.job!.phase, JobPhaseDto.done);
      await rig.offer.download();
      expect(rig.asked, hasLength(2));
    });

    test('an old finished job is not shown and not told', () async {
      final rig = _Rig()..api.jobs = [_job(JobPhaseDto.done, done: 6)];
      await rig.start();
      expect(rig.area.job, isNull);
      expect(rig.done, isEmpty);
    });

    test('a late answer for an older place is dropped', () async {
      final rig = _Rig();
      await rig.start();
      final hold = Completer<void>();
      rig.api.checkPackHold = hold.future;
      final tap = rig.offer.download();
      await _settle();
      rig.offer.setPlace(_la);
      expect(rig.area.region.title, 'California');
      expect(rig.area.busy, isFalse);
      hold.complete();
      await tap;
      expect(rig.asked, ['checkPack osm-kap baltic-kap']);
      expect(rig.pages, isEmpty);
    });

    test('a move inside the same area keeps the download going', () async {
      final rig = _Rig();
      await rig.start();
      final hold = Completer<void>();
      rig.api.checkPackHold = hold.future;
      final tap = rig.offer.download();
      await _settle();
      rig.offer.setPlace(const LatLng(54.4, 10.3));
      hold.complete();
      await tap;
      expect(rig.asked.last, 'downloadPack osm-kap baltic-kap metered=false');
    });

    test('nothing starts and nothing notifies after dispose', () async {
      final rig = _Rig();
      await rig.start();
      final hold = Completer<void>();
      rig.api.checkPackHold = hold.future;
      final tap = rig.offer.download();
      await _settle();
      rig.offer.dispose();
      final before = rig.notified;
      hold.complete();
      await tap;
      rig.api.emitDownload(_job(JobPhaseDto.downloading));
      await _settle();
      await rig.offer.load();
      rig.offer.setPlace(_la);
      expect(rig.notified, before);
      expect(rig.asked, ['checkPack osm-kap baltic-kap']);
      expect(rig.pages, isEmpty);
    });
  });
}
