// SPDX-License-Identifier: GPL-3.0-or-later

// The Android download service (Dart side), the network state and the
// Linux Charts folder. The channel is faked; Kotlin is not run here.

import 'dart:io';

import 'package:dhruva/downloads/download_service.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/network_state.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/fake_engine_api.dart';
import 'fakes/fake_network_state.dart';

const _channelName = 'org.dhruvanav.dhruva/downloads';

DownloadJobDto job(
  String id,
  JobPhaseDto phase, {
  String name = 'OpenSeaMap Baltic',
  num done = 0,
  num total = 100,
  PauseWhyDto? why,
}) => DownloadJobDto(
  id: id,
  sourceId: 'osm-kap',
  packId: id,
  name: name,
  phase: phase,
  pauseWhy: why,
  doneBytes: mb(done),
  totalBytes: mb(total),
  isUpdate: false,
  onlyUnpackLeft: false,
);

void main() {
  final binding = TestWidgetsFlutterBinding.ensureInitialized();
  late FakeEngineApi api;
  late DownloadsController controller;
  late DownloadChannel channel;
  late DownloadService service;
  late List<MethodCall> calls;
  var metered = false;

  Future<void> settle() => Future<void>.delayed(Duration.zero);

  /// A call from Kotlin to Dart, as the platform would make it.
  Future<void> fromNative(String method, [Object? args]) async {
    await binding.defaultBinaryMessenger.handlePlatformMessage(
      _channelName,
      const StandardMethodCodec().encodeMethodCall(MethodCall(method, args)),
      (_) {},
    );
    await settle();
  }

  List<String> names() => [for (final c in calls) c.method];

  setUp(() async {
    calls = [];
    metered = false;
    binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel(_channelName),
      (call) async {
        calls.add(call);
        return call.method == 'isMetered' ? metered : null;
      },
    );
    api = FakeEngineApi();
    controller = DownloadsController(api: api);
    channel = DownloadChannel();
    service = DownloadService(
      controller: controller,
      api: api,
      channel: channel,
    );
    await controller.load();
  });
  tearDown(() async {
    service.dispose();
    controller.dispose();
    await api.close();
    binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel(_channelName),
      null,
    );
  });

  test('service_follows_jobs', () async {
    // Nothing is running: the service is not started by itself.
    expect(names(), isEmpty);
    await controller.start('osm-kap', 'job1', metered: false);
    await settle();
    expect(names(), ['start']);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 42));
    await settle();
    final update = calls.lastWhere((c) => c.method == 'update');
    expect(update.arguments['title'], 'OpenSeaMap Baltic');
    expect(update.arguments['percent'], 42);
    expect(update.arguments['text'], contains('42%'));
    api.emitDownload(job('job1', JobPhaseDto.unpacking, done: 100));
    await settle();
    expect(calls.last.arguments['percent'], -1);
    expect(names(), isNot(contains('stop')));
    api.emitDownload(job('job1', JobPhaseDto.done, done: 100));
    await settle();
    expect(names().last, 'stop');
    expect(names().where((n) => n == 'start'), hasLength(1));
  });

  test('stops_when_paused_or_failed', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    await settle();
    api.emitDownload(
      job('job1', JobPhaseDto.paused, done: 10, why: PauseWhyDto.user),
    );
    await settle();
    expect(names().last, 'stop');
  });

  test('a_job_from_the_background_does_not_start_it', () async {
    // The list or an event shows a running job, but no one tapped here:
    // Android 12+ refuses a start from the background.
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    await settle();
    expect(names(), isNot(contains('start')));
  });

  test('a_failed_start_stops_the_service', () async {
    api.downloadErrors['downloadPack'] = const BridgeError(
      kind: BridgeErrorKind.noInternet,
      message: 'No connection',
    );
    await expectLater(
      controller.start('osm-kap', 'job1', metered: false),
      throwsA(isA<BridgeError>()),
    );
    await settle();
    expect(names(), ['start', 'stop']);
  });

  test('service_kept_between_queued_jobs', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 50));
    api.emitDownload(job('job2', JobPhaseDto.queued, name: 'Second'));
    await settle();
    calls.clear();
    api.emitDownload(job('job1', JobPhaseDto.done, done: 100));
    await settle();
    expect(names(), isNot(contains('stop')));
    expect(names(), isNot(contains('start')));
    // Job 2 runs on, still in the same service.
    api.emitDownload(job('job2', JobPhaseDto.downloading, name: 'Second'));
    await settle();
    expect(names(), isNot(contains('start')));
    expect(calls.last.arguments['title'], 'Second');
    api.emitDownload(job('job2', JobPhaseDto.done, name: 'Second', done: 100));
    await settle();
    expect(names().last, 'stop');
  });

  test('resume_starts_it_and_a_later_tap_starts_it_again', () async {
    await controller.resume('job1', metered: false);
    await settle();
    expect(names(), ['start']);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 1));
    api.emitDownload(job('job1', JobPhaseDto.done, done: 100));
    await settle();
    expect(names().last, 'stop');
    await controller.start('osm-kap', 'job2', metered: false);
    await settle();
    expect(names().where((n) => n == 'start'), hasLength(2));
  });

  test('timeout_pauses_job', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    api.emitDownload(job('job2', JobPhaseDto.queued, name: 'Second'));
    await settle();
    await fromNative('timeout');
    expect(api.downloadCalls, contains('pauseDownload job1'));
    expect(api.downloadCalls, contains('pauseDownload job2'));
  });

  test('notification_pause_and_cancel', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    await settle();
    await fromNative('action', 'pause');
    expect(api.downloadCalls, contains('pauseDownload job1'));
    await fromNative('action', 'cancel');
    expect(api.downloadCalls, contains('cancelDownload job1'));
  });

  test('metered_changes_reach_engine', () async {
    final net = FakeNetworkState(true);
    final link = NetworkEngineLink(network: net, api: api)..start();
    await settle();
    expect(api.metered, isTrue, reason: 'the first read is sent');
    net.set(false);
    await settle();
    expect(api.metered, isFalse);
    net.set(true);
    await settle();
    expect(api.metered, isTrue);
    link.dispose();
    net.set(false);
    await settle();
    expect(api.metered, isTrue, reason: 'no more after dispose');
    await net.close();
  });

  test('android_network_state_reads_and_follows_the_channel', () async {
    final net = AndroidNetworkState(channel);
    metered = true;
    expect(await net.metered(), isTrue);
    expect(await net.unknown(), isFalse);
    final seen = <bool>[];
    final sub = net.meteredChanges.listen(seen.add);
    await fromNative('meteredChanged', false);
    await fromNative('meteredChanged', true);
    expect(seen, [false, true]);
    await sub.cancel();
  });

  test('parse_networkmanager_metered', () {
    expect(parseNmMetered('no (guessed)\n\nno\n'), isFalse);
    expect(parseNmMetered('no\nyes (guessed)\n'), isTrue);
    expect(parseNmMetered('yes\n'), isTrue);
    expect(parseNmMetered('unknown\n'), isNull);
    expect(parseNmMetered(''), isNull);
  });

  group('linux network state', () {
    test('reports_unknown_when_it_cannot_tell', () async {
      final net = LinuxNetworkState(read: () async => null);
      expect(await net.metered(), isFalse, reason: 'first downloads go on');
      expect(await net.unknown(), isTrue, reason: 'updates wait');
    });
    test('uses_the_networkmanager_answer', () async {
      var answer = true;
      final net = LinuxNetworkState(read: () async => answer);
      expect(await net.metered(), isTrue);
      expect(await net.unknown(), isFalse);
      answer = false;
      expect(await net.metered(), isFalse);
    });
    test('a_failing_read_is_unknown', () async {
      final net = LinuxNetworkState(read: () async => throw 'no nmcli');
      expect(await net.metered(), isFalse);
      expect(await net.unknown(), isTrue);
    });
  });

  test('linux_library_dir_created', () async {
    final data = Directory.systemTemp.createTempSync('dhruva-lib-');
    addTearDown(() => data.deleteSync(recursive: true));
    final dirs = linuxLibraryDirs(data.path);
    expect(dirs, ['${data.path}/Charts']);
    expect(Directory('${data.path}/Charts').existsSync(), isTrue);
    // Again: nothing breaks, nothing is lost.
    File('${data.path}/Charts/keep').writeAsStringSync('x');
    expect(linuxLibraryDirs(data.path), dirs);
    expect(File('${data.path}/Charts/keep').existsSync(), isTrue);
    // A data dir that cannot hold it gives no folder, not a crash.
    final file = File('${data.path}/afile')..writeAsStringSync('x');
    expect(linuxLibraryDirs(file.path), isEmpty);
  });

  test('default_network_state_is_unmetered_and_known', () async {
    const net = DefaultNetworkState();
    expect(await net.metered(), isFalse);
    expect(await net.unknown(), isFalse);
  });
}
