// SPDX-License-Identifier: GPL-3.0-or-later

// The Android download service (Dart side), the network state and the
// Linux Charts folder. The channel is faked; Kotlin is not run here.

import 'dart:async' show Completer;
import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/download_service.dart';
import 'package:dhruva/downloads/downloads_list.dart' show pauseLine;
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/network_state.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:material_ui/material_ui.dart' show Key, Size;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/download_fixtures.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

const _channelName = 'org.dhruvanav.dhruva/downloads';

DownloadJobDto job(
  String id,
  JobPhaseDto phase, {
  String name = 'OpenSeaMap Baltic',
  num done = 0,
  num total = 100,
  PauseWhyDto? why,
  bool waitingForScan = false,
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
  keptAfterCancel: false,
  waitingForScan: waitingForScan,
);

void main() {
  final binding = TestWidgetsFlutterBinding.ensureInitialized();
  late FakeEngineApi api;
  late int asked;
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
    asked = 0;
    controller = DownloadsController(api: api);
    channel = DownloadChannel();
    service = DownloadService(
      controller: controller,
      api: api,
      channel: channel,
      askNotifications: () async => asked++,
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

  test('an_instant_refusal_sends_no_start_and_no_stop', () async {
    // A start then a stop at once could reach Android before the service
    // went foreground, which crashes the app. The service starts only once
    // the engine took the job.
    for (final kind in [
      BridgeErrorKind.meteredUpdate,
      BridgeErrorKind.busy,
      BridgeErrorKind.notFound,
      BridgeErrorKind.invalidInput,
      BridgeErrorKind.noInternet,
    ]) {
      api.downloadErrors['downloadPack'] = BridgeError(
        kind: kind,
        message: 'refused',
      );
      await expectLater(
        controller.start('osm-kap', 'job1', metered: false),
        throwsA(isA<BridgeError>()),
      );
      api.downloadErrors['resumeDownload'] = BridgeError(
        kind: kind,
        message: 'refused',
      );
      await expectLater(
        controller.resume('job1', metered: false),
        throwsA(isA<BridgeError>()),
      );
      await settle();
      expect(names(), isEmpty, reason: '$kind');
      expect(asked, 0, reason: '$kind');
      expect(controller.moveToBack, isNull);
    }
  });

  test('start_waits_for_the_engine_to_take_the_job', () async {
    final answer = Completer<String>();
    api.downloadHold = answer.future;
    final started = controller.start('osm-kap', 'job1', metered: false);
    await settle();
    expect(names(), isEmpty);
    answer.complete('job1');
    await started;
    await settle();
    expect(names(), ['start']);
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

  test('resumed_job_held_by_the_first_scan_says_so', () async {
    // #105: a job from an earlier run waits for the first chart scan, not
    // "in line" behind nothing.
    await controller.resume('job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.queued, waitingForScan: true));
    api.emitDownload(job('job2', JobPhaseDto.queued, name: 'Second'));
    await settle();
    final update = calls.lastWhere((c) => c.method == 'update');
    expect(update.arguments['title'], 'OpenSeaMap Baltic');
    expect(
      update.arguments['text'],
      'Waiting for charts to load · 1 more waiting',
    );
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    await settle();
    expect(calls.last.arguments['text'], 'Downloading · 10% · 1 more waiting');
  });

  test('only_waiting_jobs_are_counted_together', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.queued));
    await settle();
    String text() =>
        calls.lastWhere((c) => c.method == 'update').arguments['text']
            as String;
    expect(text(), 'Waiting');
    api.emitDownload(job('job2', JobPhaseDto.queued, name: 'Second'));
    await settle();
    expect(text(), '2 waiting');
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
    // Both pause with the timeout reason, not as a user pause.
    expect(api.downloadCalls, contains('pauseForTimeout job1'));
    expect(api.downloadCalls, contains('pauseForTimeout job2'));
    expect(
      api.downloadCalls.where((c) => c.startsWith('pauseDownload')),
      isEmpty,
    );
    // The service has ended: Back no longer waits on it, and the next tap
    // starts it again.
    expect(controller.moveToBack, isNull);
    api.emitDownload(
      job('job1', JobPhaseDto.paused, why: PauseWhyDto.timedOut),
    );
    await settle();
    expect(names().where((n) => n == 'stop'), isEmpty);
    calls.clear();
    await controller.resume('job1', metered: false);
    await settle();
    expect(names().first, 'start');
  });

  test('timeout_also_pauses_a_job_whose_start_is_in_flight', () async {
    // The service runs for job1; job2's Download is still being answered.
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    await settle();
    final answer = Completer<String>();
    api.downloadHold = answer.future;
    final started = controller.start('osm-kap', 'job2', metered: false);
    await settle();
    await fromNative('timeout');
    // The answer comes after the service ended: job2 is paused, and the
    // service is not started again for it.
    calls.clear();
    answer.complete('job2');
    await started;
    await settle();
    expect(api.downloadCalls, contains('pauseForTimeout job1'));
    expect(api.downloadCalls, contains('pauseForTimeout job2'));
    expect(names(), isNot(contains('start')));
  });

  test('timeout_pauses_a_job_made_but_not_shown_yet', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    await settle();
    // job1 is known to the service by id only: no event has come.
    await fromNative('timeout');
    expect(api.downloadCalls, contains('pauseForTimeout job1'));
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

  test('notification_cancel_cancels_only_the_shown_job', () async {
    await controller.start('osm-kap', 'job1', metered: false);
    api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
    api.emitDownload(job('job2', JobPhaseDto.queued, name: 'Second'));
    api.emitDownload(job('job3', JobPhaseDto.queued, name: 'Third'));
    await settle();
    await fromNative('action', 'cancel');
    expect(api.downloadCalls.where((c) => c.startsWith('cancelDownload')), [
      'cancelDownload job1',
    ]);
    // Pause still pauses every job.
    await fromNative('action', 'pause');
    expect(api.downloadCalls.where((c) => c.startsWith('pauseDownload')), [
      'pauseDownload job2',
      'pauseDownload job3',
    ]);
  });

  test('wait_for_wifi_does_not_start_the_service', () async {
    await controller.start(
      'osm-kap',
      'job1',
      metered: false,
      waitForWifi: true,
    );
    await settle();
    expect(names(), isEmpty);
    expect(asked, 0);
  });

  test('notification_permission_asked_once_and_never_blocks', () async {
    service.dispose();
    service = DownloadService(
      controller: controller,
      api: api,
      channel: channel,
      askNotifications: () async {
        asked++;
        throw StateError('refused');
      },
    );
    await controller.start('osm-kap', 'job1', metered: false);
    await settle();
    expect(asked, 1);
    expect(names(), ['start'], reason: 'the download goes on');
    await controller.start('osm-kap', 'job2', metered: false);
    await settle();
    expect(asked, 1);
  });

  group('service refused', () {
    DownloadJobDto paused(String id) =>
        job(id, JobPhaseDto.paused, why: PauseWhyDto.serviceRefused);

    test('kotlin_reports_refusal_pauses_every_active_job', () async {
      await controller.start('osm-kap', 'job1', metered: false);
      api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
      api.emitDownload(job('job2', JobPhaseDto.queued, name: 'Second'));
      await settle();
      await fromNative('refused', 'not allowed');
      expect(api.downloadCalls, contains('pauseForServiceRefused job1'));
      expect(api.downloadCalls, contains('pauseForServiceRefused job2'));
      expect(controller.moveToBack, isNull);
      // The engine's answer: the rows say why.
      api.emitDownload(paused('job1'));
      await settle();
      expect(
        pauseLine(controller.jobs.first.pauseWhy),
        'Android stopped the download in the background. Tap Resume.',
      );
    });

    test('a_failing_start_call_pauses_the_job_it_made', () async {
      binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel(_channelName),
        (call) async {
          calls.add(call);
          if (call.method == 'start') {
            throw PlatformException(code: 'downloads', message: 'not allowed');
          }
          return null;
        },
      );
      // The app keeps running: nothing throws to the caller.
      final id = await controller.start('osm-kap', 'job1', metered: false);
      expect(id, 'job1');
      await settle();
      expect(api.downloadCalls, contains('pauseForServiceRefused job1'));
      expect(names(), ['start']);
    });

    test('a_refused_job_that_is_gone_does_not_throw', () async {
      api.downloadErrors['pauseForServiceRefused'] = const BridgeError(
        kind: BridgeErrorKind.notFound,
        message: 'gone',
      );
      await controller.start('osm-kap', 'job1', metered: false);
      api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
      await settle();
      await fromNative('refused', 'x');
      expect(controller.jobs, isNotEmpty);
    });

    testWidgets('anchor_and_mob_state_untouched', (tester) async {
      final alarm = FakeAlarmService();
      final player = FakeAlarmPlayer();
      final app = FakeEngineApi()
        ..boat = true
        ..fix = PositionFixDto(
          pos: LatLonDto(lat: 15, lon: 73.8),
          sogKn: 0,
          accuracyM: 5,
          timeMs: 1766000000000,
          source: FixSourceDto.device,
        );
      addTearDown(app.close);
      final ctl = DownloadsController(api: app);
      final svc = DownloadService(controller: ctl, api: app, channel: channel);
      addTearDown(() {
        svc.dispose();
        ctl.dispose();
      });
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: app,
          alarmService: alarm,
          alarmPlayer: player,
          downloads: ctl,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      // The anchor is armed (the watch starts its own service) and a man
      // overboard is active, before the refusal.
      app.armAnchor(null, 50);
      app.markMob();
      await tester.pump(const Duration(milliseconds: 200));
      expect(alarm.running, isTrue, reason: 'the watch started its service');
      expect(app.mob.active, isTrue);
      String snap() =>
          '${app.anchor.kind}|${app.disarms}|${app.mob.active}|'
          '${app.mob.marks.length}|${app.mobCalls}|${alarm.running}|'
          '${alarm.starts}|${alarm.watching}|${alarm.events}|${alarm.stops}|'
          '${alarm.permissionRequests}|${alarm.backgrounds}|${player.plays}|'
          '${player.playing}';
      final before = snap();
      final callsBefore = List.of(app.downloadCalls);
      await ctl.start('osm-kap', 'job1', metered: false);
      app.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
      await tester.pump(const Duration(milliseconds: 50));
      // Real async: the fake-async zone never finishes a platform message.
      await tester.runAsync(
        () =>
            fromNative('refused', 'ForegroundServiceStartNotAllowedException'),
      );
      await tester.pump(const Duration(milliseconds: 50));
      expect(
        app.downloadCalls.skip(callsBefore.length),
        contains('pauseForServiceRefused job1'),
      );
      expect(snap(), before);
      expect(app.anchor.kind, AnchorStateKind.watching);
      // The app is still up, the chart is on screen, no alarm is showing.
      expect(find.byKey(const Key('alarmScreen')), findsNothing);
      expect(tester.takeException(), isNull);
    });
  });

  group('back while a download runs', () {
    late List<String> platformCalls;

    Future<void> pumpApp(WidgetTester tester) async {
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
          downloads: controller,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      platformCalls = [];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          platformCalls.add(call.method);
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
    }

    testWidgets('moves_to_back_instead_of_leaving', (tester) async {
      await pumpApp(tester);
      await controller.start('osm-kap', 'job1', metered: false);
      api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
      await tester.pump(const Duration(milliseconds: 50));
      // Leaving takes two: the first only asks.
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(names(), contains('moveToBack'));
      expect(platformCalls, isNot(contains('SystemNavigator.pop')));
    });

    testWidgets('a_failing_move_leaves_the_app', (tester) async {
      await pumpApp(tester);
      binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel(_channelName),
        (call) async {
          calls.add(call);
          if (call.method == 'moveToBack') {
            throw PlatformException(code: 'x', message: 'no');
          }
          return call.method == 'isMetered' ? metered : null;
        },
      );
      await controller.start('osm-kap', 'job1', metered: false);
      api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
      await tester.pump(const Duration(milliseconds: 50));
      // Leaving takes two: the first only asks.
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(names(), contains('moveToBack'));
      expect(platformCalls, contains('SystemNavigator.pop'));
    });

    testWidgets('leaves_when_nothing_runs', (tester) async {
      await pumpApp(tester);
      // Leaving takes two: the first only asks.
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(names(), isNot(contains('moveToBack')));
      expect(platformCalls, contains('SystemNavigator.pop'));
    });

    testWidgets('leaves_after_the_last_job_ends', (tester) async {
      await pumpApp(tester);
      await controller.start('osm-kap', 'job1', metered: false);
      api.emitDownload(job('job1', JobPhaseDto.downloading, done: 10));
      api.emitDownload(job('job1', JobPhaseDto.done, done: 100));
      await tester.pump(const Duration(milliseconds: 50));
      // Leaving takes two: the first only asks.
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(names(), isNot(contains('moveToBack')));
      expect(platformCalls, contains('SystemNavigator.pop'));
    });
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
      final net = LinuxNetworkState(
        read: () async => answer,
        cache: Duration.zero,
      );
      expect(await net.metered(), isTrue);
      expect(await net.unknown(), isFalse);
      answer = false;
      expect(await net.metered(), isFalse);
    });
    test('fresh_reads_that_differ_reach_the_engine', () async {
      // The network went from metered to not: the engine is told.
      var answer = true;
      final net = LinuxNetworkState(
        read: () async => answer,
        cache: Duration.zero,
      );
      final link = NetworkEngineLink(network: net, api: api)..start();
      await settle();
      expect(api.metered, isTrue);
      answer = false;
      expect(await net.metered(), isFalse); // a screen reads again
      await settle();
      expect(api.metered, isFalse);
      // The same answer again changes nothing.
      final n = api.downloadCalls.where((c) => c.startsWith('setMetered'));
      await net.metered();
      await settle();
      expect(
        api.downloadCalls.where((c) => c.startsWith('setMetered')),
        hasLength(n.length),
      );
      link.dispose();
    });

    test('unknown_network_never_tells_the_engine_metered', () async {
      // #121: no NetworkManager. Wait for Wi-Fi no longer sets the flag,
      // and nothing else does: reads of an unknown network say "not
      // metered", so updates and other jobs are not held.
      final net = LinuxNetworkState(
        read: () async => null,
        cache: Duration.zero,
      );
      final link = NetworkEngineLink(network: net, api: api)..start();
      await settle();
      await controller.start(
        'osm-kap',
        'job1',
        metered: false,
        waitForWifi: true,
      );
      await net.unknown();
      await net.metered();
      await settle();
      expect(api.metered, isFalse);
      expect(api.downloadCalls, isNot(contains('setMetered true')));
      link.dispose();
    });

    test('one_read_serves_one_screen', () async {
      var reads = 0;
      var t = DateTime(2026, 12, 24, 10);
      final net = LinuxNetworkState(
        read: () async {
          reads++;
          return false;
        },
        now: () => t,
      );
      await net.metered();
      await net.unknown();
      expect(reads, 1);
      t = t.add(const Duration(seconds: 3));
      await net.metered();
      expect(reads, 2);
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
