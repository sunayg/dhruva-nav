// SPDX-License-Identifier: GPL-3.0-or-later

// The plugin host on a real device (plan: plugin system, Task 19). Runs the
// real engine with the real plugin host (a child process on Linux, an
// isolated service on Android) and the packed range-rings sample plugin:
//
// 1. the plugin installs, runs, and its layer is listed;
// 2. an anchor watch is armed on the simulator, the host is killed the way
//    the system would kill it, and the anchor alarm still sounds on time
//    while the host comes back and the plugin is not struck for it;
// 3. Android only: the host process has no network.
//
// The package is made by `scripts/pack-test-plugin.sh` (it is not in git).
// Run on Linux:   flutter test integration_test/plugins_test.dart -d linux
// Run on Android: flutter test integration_test/plugins_test.dart -d <device>
// CI: the `android-emulator` job in .github/workflows/flutter.yml.

import 'dart:io';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/src/rust/frb_generated.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

/// Android only: the test hooks of `PluginTestChannel.kt` (debuggable builds).
const _hooks = MethodChannel('org.dhruvanav.dhruva/plugin_test');

/// The first host kind (GPL-compatible plugins): range-rings is Apache or MIT.
const _hostKind = 0;

/// Poll [check] until it is true or [within] has passed.
Future<void> _until(
  String what,
  bool Function() check, {
  Duration within = const Duration(seconds: 120),
}) async {
  final end = DateTime.now().add(within);
  while (!check()) {
    if (DateTime.now().isAfter(end)) fail('timed out waiting for: $what');
    await Future<void>.delayed(const Duration(milliseconds: 100));
  }
}

/// End the plugin host the way the system would: SIGKILL, not our doing.
Future<void> _killHost() async {
  if (Platform.isAndroid) {
    final sent = await _hooks.invokeMethod<bool>('killForTest', {
      'kind': _hostKind,
    });
    expect(sent, isTrue, reason: 'the host service was not running');
    return;
  }
  // Linux: the host is a child of this process.
  final children = await Process.run('pgrep', [
    '-P',
    '$pid',
    '-f',
    'dhruva-plugin-host --fd',
  ]);
  final pids = (children.stdout as String)
      .split('\n')
      .map((l) => int.tryParse(l.trim()))
      .whereType<int>()
      .toList();
  expect(pids, isNotEmpty, reason: 'no plugin host child of this app');
  for (final p in pids) {
    Process.killPid(p, ProcessSignal.sigkill);
  }
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'range rings run; a killed host never silences the anchor alarm',
    (tester) async {
      await RustLib.init();
      final dir = await Directory.systemTemp.createTemp('dhruva-plugins-');
      addTearDown(() => dir.delete(recursive: true));
      final api = await BridgeEngineApi.open(
        dataDir: dir.path,
        chartDirs: const [],
      );

      final events = <EngineEventDto>[];
      final sub = api.events().listen(events.add);
      addTearDown(sub.cancel);

      // 1. Install and run the sample plugin.
      final ByteData data;
      try {
        data = await rootBundle.load(
          'assets/test-plugins/range-rings.dhruvaplugin',
        );
      } catch (_) {
        fail('no test plugin: run scripts/pack-test-plugin.sh first');
      }
      final bytes = data.buffer.asUint8List(
        data.offsetInBytes,
        data.lengthInBytes,
      );
      final InstallOfferDto offer;
      try {
        offer = await api.pluginInspect(bytes);
        await api.pluginInstall(offer.token, turnOn: true);
      } on BridgeError catch (e) {
        fail('the test plugin was refused: ${e.kind.name}: ${e.message}');
      }
      final id = offer.manifest.id;

      Future<PluginInfoDto?> info() async {
        final all = await api.plugins();
        for (final p in all) {
          if (p.id == id) return p;
        }
        return null;
      }

      PluginInfoDto? last;
      Future<void> untilState(PluginStateDto want) async {
        final end = DateTime.now().add(const Duration(seconds: 180));
        while (true) {
          last = await info();
          if (last?.state == want) return;
          if (DateTime.now().isAfter(end)) {
            fail(
              'plugin never became $want: ${last?.state} ${last?.stateReason} '
              '(plugins off: ${api.pluginsOffReason()})',
            );
          }
          await Future<void>.delayed(const Duration(milliseconds: 200));
        }
      }

      await untilState(PluginStateDto.running);
      final layers = await api.pluginLayers();
      expect(
        layers.where((l) => l.plugin == id).map((l) => l.layer),
        contains('rings'),
      );

      // 2. An armed anchor watch on the simulator, then the host is killed.
      api.setBoatGps(true);
      const start = LatLonDto(lat: 41.5, lon: -71.3);
      api.setSimulator(const SimConfigDto(start: start, sogKn: 0, cogDeg: 0));
      await _until('a first simulator fix', () => api.lastFix() != null);
      api.armAnchor(null, 30);
      await _until(
        'the anchor to be watching',
        () => api.anchorState().kind == AnchorStateKind.watching,
      );

      final beforeKill = events.length;
      await _killHost();
      // The boat now drags out of the 30 m circle. The alarm must come on
      // time, with the host dead and while it restarts.
      final dragStart = DateTime.now();
      api.setSimulator(const SimConfigDto(start: start, sogKn: 8, cogDeg: 90));
      await _until(
        'the anchor alarm',
        () => events.skip(beforeKill).any((e) => e.anchor?.isAlarm == true),
        within: const Duration(seconds: 60),
      );
      final alarmAfter = DateTime.now().difference(dragStart);
      // 30 m at 8 kn is ~7 s; the alarm is the engine's own, never the host's.
      expect(alarmAfter, lessThan(const Duration(seconds: 30)));
      expect(api.anchorState().isAlarm, isTrue);

      // The system kill is nobody's strike: the engine noticed (the plugin
      // went back to Starting), restarted the host after a short back-off, and
      // the plugin runs again, not turned off or stopped.
      await _until(
        'the engine to notice the dead host',
        () => events
            .skip(beforeKill)
            .any(
              (e) =>
                  e.plugin?.kind == PluginEventKind.stateChanged &&
                  e.plugin?.plugin == id,
            ),
      );
      await untilState(PluginStateDto.running);
      expect(last?.stateReason, isNull);
      expect(api.pluginsOffReason(), isNull);
      final again = await api.pluginLayers();
      expect(again.where((l) => l.plugin == id), isNotEmpty);

      // 3. Android: the host process has no network.
      if (Platform.isAndroid) {
        final reaches = await _hooks.invokeMethod<bool>('probeNetworkForTest', {
          'kind': _hostKind,
        });
        expect(
          reaches,
          isFalse,
          reason: 'the isolated host reached the network',
        );
      }

      api.setSimulator(null);
      api.disarmAnchor();
    },
    timeout: const Timeout(Duration(minutes: 10)),
  );
}
