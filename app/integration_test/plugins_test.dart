// SPDX-License-Identifier: GPL-3.0-or-later

// The plugin host on a real device (plan: plugin system, Task 19). Runs the
// real engine with the real plugin host (a child process on Linux, an
// isolated service on Android) and the packed range-rings sample plugin:
//
// 1. the plugin installs, runs, and its layer is listed; a second plugin
//    (storage-probe) writes a file in its data folder in three parts and reads
//    it back through the engine, and says "storage ok" in its panel;
// 2. a safety path runs on the simulator, the host is killed the way the
//    system would kill it, and the engine still acts on time while the host
//    comes back and the plugin is not struck for it: the anchor alarm where
//    the anchor watch may run (Linux), route following where it may not
//    (Android: a phone's own GPS never runs the anchor watch, #86);
// 3. Android only: the host process has no network.
//
// The package is made by `scripts/pack-test-plugin.sh` (it is not in git).
// Run on Linux:   flutter test integration_test/plugins_test.dart -d linux
// Run on Android: flutter test integration_test/plugins_test.dart -d <device>
// CI: the `android-emulator` job in .github/workflows/flutter.yml.

import 'dart:async';
import 'dart:io';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/engine/ids.dart';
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

/// Install `assets/test-plugins/<name>.dhruvaplugin` and turn it on; its id.
Future<String> _install(BridgeEngineApi api, String name) async {
  final ByteData data;
  try {
    data = await rootBundle.load('assets/test-plugins/$name.dhruvaplugin');
  } catch (_) {
    fail('no test plugin $name: run scripts/pack-test-plugin.sh first');
  }
  final bytes = data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes);
  try {
    final offer = await api.pluginInspect(bytes);
    await api.pluginInstall(offer.token, turnOn: true);
    return offer.manifest.id;
  } on BridgeError catch (e) {
    fail('the test plugin $name was refused: ${e.kind.name}: ${e.message}');
  }
}

Future<PluginInfoDto?> _info(BridgeEngineApi api, String id) async {
  for (final p in await api.plugins()) {
    if (p.id == id) return p;
  }
  return null;
}

/// The text of the `status` node of the probe's panel, or null before the
/// panel is there.
String? _statusText(BridgeEngineApi api, String id) {
  final root = api.pluginPanel(id, 'main');
  if (root == null) return null;
  for (final c in root.children) {
    if (c.id == 'status') return c.text;
  }
  return null;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'range rings run; a killed host never stops the engine\'s safety work',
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
      // Not awaited, on purpose. The bridge's event stream is an `async*`
      // generator parked at `await for` on a port. Cancelling it completes
      // only when the generator next reaches a `yield`, i.e. when the engine
      // sends another event. After a failed step nothing more comes, so an
      // awaited `sub.cancel()` never returned and the test ended only at its
      // 10-minute timeout.
      addTearDown(() => unawaited(sub.cancel()));

      // 1. Install and run the sample plugin.
      final id = await _install(api, 'range-rings');

      PluginInfoDto? last;
      Future<void> untilState(PluginStateDto want, {String? plugin}) async {
        final which = plugin ?? id;
        final end = DateTime.now().add(const Duration(seconds: 180));
        while (true) {
          last = await _info(api, which);
          if (last?.state == want) return;
          if (DateTime.now().isAfter(end)) {
            fail(
              'plugin $which never became $want: ${last?.state} '
              '${last?.stateReason} (plugins off: ${api.pluginsOffReason()})',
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

      // The second plugin writes a 2.5 MiB file in three parts into its data
      // folder and reads it back, all through the engine (the host has no
      // file handle). It says so in its panel.
      final probe = await _install(api, 'storage-probe');
      await untilState(PluginStateDto.running, plugin: probe);
      await _until(
        'the storage probe to say it is done',
        () => _statusText(api, probe) != null,
      );
      expect(_statusText(api, probe), 'storage ok');

      // 2. A safety path on the simulator, then the host is killed.
      const start = LatLonDto(lat: 41.5, lon: -71.3);
      final anchor = api.anchorAllowed();
      if (anchor) api.setBoatGps(true);
      api.setSimulator(const SimConfigDto(start: start, sogKn: 0, cogDeg: 0));
      await _until('a first simulator fix', () => api.lastFix() != null);
      if (anchor) {
        api.armAnchor(null, 30);
        await _until(
          'the anchor to be watching',
          () => api.anchorState().kind == AnchorStateKind.watching,
        );
      } else {
        // A route east: the first point about 150 m away (past the 93 m
        // arrival circle), then another 500 m on.
        WaypointDto wp(String name, double lon) => WaypointDto(
          id: newId(),
          name: name,
          pos: LatLonDto(lat: 41.5, lon: lon),
        );
        final route = RouteDto(
          id: newId(),
          name: 'Host test',
          points: [wp('A', -71.2982), wp('B', -71.2922)],
        );
        await api.saveRoute(route);
        await api.activateRoute(route.id);
        await _until(
          'the route to be followed',
          () => api.followStatus()?.nextIndex == 0,
        );
      }

      final beforeKill = events.length;
      await _killHost();
      // The boat now moves at 8 kn: out of the 30 m anchor circle, or past
      // the route's first point. The engine must act on time, with the host
      // dead and while it restarts.
      final dragStart = DateTime.now();
      api.setSimulator(const SimConfigDto(start: start, sogKn: 8, cogDeg: 90));
      if (anchor) {
        await _until(
          'the anchor alarm',
          () => events.skip(beforeKill).any((e) => e.anchor?.isAlarm == true),
          within: const Duration(seconds: 60),
        );
      } else {
        await _until(
          'route following to reach the first point',
          () => events
              .skip(beforeKill)
              .any((e) => (e.follow?.nextIndex ?? 0) >= 1),
          within: const Duration(seconds: 60),
        );
      }
      final actedAfter = DateTime.now().difference(dragStart);
      // 30 m at 8 kn is ~7 s (57 m to the arrival circle ~14 s); it is the
      // engine's own work, never the host's.
      expect(actedAfter, lessThan(const Duration(seconds: 30)));
      if (anchor) expect(api.anchorState().isAlarm, isTrue);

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
      if (anchor) {
        api.disarmAnchor();
      } else {
        api.deactivateRoute();
      }
    },
    timeout: const Timeout(Duration(minutes: 10)),
  );
}
