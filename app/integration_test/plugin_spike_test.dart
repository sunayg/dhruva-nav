// SPDX-License-Identifier: GPL-3.0-or-later

// Android plugin-host spike (plan: plugin-system, Task 1; throwaway, never
// merged). One test per check of the brief: `check1_...` to `check7_...` are
// must-pass; `check8_...` to `check12_...` only record. Each test writes
// `spike_check_<n>.json` into the app's external files dir (Test Lab pulls it)
// and prints `DHRUVA_SPIKE` lines to logcat. A check that cannot be measured
// FAILS with result NOT_MEASURABLE; it is never skipped.
//
// The host runs in an isolated Android service (PluginHostService). Kotlin
// (SpikeChannel) binds and kills it; the Rust protocol client
// (spike/android-client, libspike_client.so) talks to it over the passed
// socket, through dart:ffi inside Isolate.run.

import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/src/rust/frb_generated.dart';
import 'package:ffi/ffi.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';

const _channel = MethodChannel('org.dhruvanav.dhruva/spike');

/// A call to the Kotlin side.
Future<Map<String, dynamic>> k(
  String method, [
  Map<String, Object?>? args,
]) async {
  final s = await _channel.invokeMethod<String>(method, jsonEncode(args ?? {}));
  return jsonDecode(s!) as Map<String, dynamic>;
}

String _rpcSync(String req) {
  final lib = DynamicLibrary.open('libspike_client.so');
  final rpc = lib
      .lookupFunction<
        Pointer<Utf8> Function(Pointer<Utf8>),
        Pointer<Utf8> Function(Pointer<Utf8>)
      >('spike_rpc');
  final free = lib
      .lookupFunction<
        Void Function(Pointer<Utf8>),
        void Function(Pointer<Utf8>)
      >('spike_free');
  final p = req.toNativeUtf8();
  final r = rpc(p);
  malloc.free(p);
  final out = r.toDartString();
  free(r);
  return out;
}

/// A call to the Rust protocol client (blocks in its own isolate).
Future<Map<String, dynamic>> rpc(Map<String, Object?> req) async {
  final text = jsonEncode(req);
  final out = await Isolate.run(() => _rpcSync(text));
  return jsonDecode(out) as Map<String, dynamic>;
}

late String _dir; // the .wasm files
late String _ext; // external files dir (results)
late int _cores;
late int _workers;
Map<String, dynamic> _hostInfo = {};

/// The JIT probe, run once in the throwaway `:jitprobe` process before any host.
Map<String, dynamic> _probe = {};

/// The one notice the app shows when plugins are off for this run.
const pluginsOffNotice = 'Plugins need a newer phone system';

String wasm(String name) => '$_dir/$name.wasm';

void _log(String m) {
  // ignore: avoid_print
  print('DHRUVA_SPIKE ${DateTime.now().toIso8601String()} $m');
}

/// Bind the service in `mode` (0 host, 1 echo, 2 flood), connect the client.
Future<Map<String, dynamic>> startHost({
  int mode = 0,
  bool hello = true,
}) async {
  final b = await k('bind', {'mode': mode, 'workers': _workers});
  if (b['error'] != null) {
    throw StateError('bind: ${b['error']} (${b['notice'] ?? ''})');
  }
  final c = await rpc({
    'op': 'connect',
    'fd': b['fd'],
    'mode': const ['host', 'echo', 'flood'][mode],
  });
  if (c['error'] != null) throw StateError('connect: ${c['error']}');
  if (mode == 0 && hello) {
    final h = await rpc({'op': 'hello'});
    b['hello'] = h;
    if (h['ok'] != true) throw StateError('no Hello from the host: $h');
    _hostInfo = await k('hostInfo');
    b['host_info'] = _hostInfo;
  }
  return b;
}

Future<void> stopHost() async {
  await rpc({'op': 'close'});
  await k('unbind');
}

Future<Map<String, dynamic>> load(
  String id,
  String wasmName, {
  int memMib = 128,
  int quickMs = 2000,
  int? dataFd,
}) => rpc({
  'op': 'load',
  'id': id,
  'path': wasm(wasmName),
  'mem_mib': memMib,
  'quick_ms': quickMs,
  'data_fd': ?dataFd,
});

Future<Map<String, dynamic>> cmd(
  String id,
  String name,
  Map<String, Object?> args, {
  int waitMs = 10000,
  bool job = false,
}) => rpc({
  'op': 'call',
  'id': id,
  'cmd': name,
  'args': {
    for (final e in args.entries)
      e.key: e.value is int ? {'int': e.value} : {'text': e.value},
  },
  'wait_ms': waitMs,
  'job': job,
});

double _median(List<double> v) {
  final s = [...v]..sort();
  return s[s.length ~/ 2];
}

/// One check: collects numbers in `r`, writes the JSON before it asserts.
/// `ensure(false, why)` is a FAIL; `nm(why)` says it could not be measured
/// here (result NOT_MEASURABLE, still a failing test, never a pass).
Future<void> check(
  int n,
  String name,
  Future<void> Function(
    Map<String, dynamic> r,
    void Function(bool ok, String why) ensure,
    void Function(String why) nm,
  )
  body, {
  String? label,
}) async {
  final r = <String, dynamic>{
    'check': label ?? '$n',
    'name': name,
    'started': DateTime.now().toIso8601String(),
  };
  final failures = <String>[];
  final notMeasurable = <String>[];
  void ensure(bool ok, String why) {
    if (!ok) failures.add(why);
  }

  void nm(String why) => notMeasurable.add(why);

  _hostInfo = {};
  try {
    r['device_info'] = await k('deviceInfo');
    await body(r, ensure, nm);
  } catch (e, st) {
    failures.add('exception: $e');
    r['stack'] = '$st'.split('\n').take(8).join('\n');
  }
  r['host_info'] = _hostInfo;
  r['jit_probe'] = _probe;
  r['cranelift_ok'] = _probe['cranelift_ok'];
  final record = n >= 8;
  r['failures'] = failures;
  r['not_measurable'] = notMeasurable;
  r['result'] = failures.isNotEmpty
      ? 'FAIL'
      : notMeasurable.isNotEmpty
      ? 'NOT_MEASURABLE'
      : (record ? 'RECORDED' : 'PASS');
  final text = const JsonEncoder.withIndent('  ').convert(r);
  File('$_ext/spike_check_${label ?? n}.json').writeAsStringSync(text);
  for (final line in text.split('\n')) {
    _log('check${label ?? n} $line');
  }
  if (failures.isNotEmpty || notMeasurable.isNotEmpty) {
    fail(
      'check ${label ?? n}: ${[...failures, ...notMeasurable.map((x) => 'not measurable: $x')].join('; ')}',
    );
  }
}

BridgeEngineApi? _api;

/// The real Rust engine (once per run), Boat GPS on, no charts.
Future<BridgeEngineApi> openEngine() async {
  final have = _api;
  if (have != null) return have;
  await RustLib.init();
  final dataDir = Directory(
    '$_ext/spike-engine-${DateTime.now().millisecondsSinceEpoch}',
  )..createSync(recursive: true);
  final api = await BridgeEngineApi.open(
    dataDir: dataDir.path,
    chartDirs: const [],
  );
  api.setBoatGps(true);
  return _api = api;
}

/// Boat starts on the anchor, 30 m circle, and sails out at 30 kn. Time =
/// anchor alarm event minus first simulator fix (the engine's 1 s tick phase
/// cancels).
Future<Map<String, dynamic>> alarmRun(BridgeEngineApi api, String label) async {
  api.setSimulator(null);
  try {
    api.disarmAnchor();
  } catch (_) {}
  await Future<void>.delayed(const Duration(seconds: 1));
  const start = LatLonDto(lat: 10, lon: 70);
  final sw = Stopwatch();
  int? tFirst;
  int? tAlarm;
  final done = Completer2();
  final sub = api.events().listen((e) {
    if (e.kind == EngineEventKind.fix &&
        e.fix?.source == FixSourceDto.simulator &&
        tFirst == null) {
      tFirst = sw.elapsedMilliseconds;
    }
    if (e.kind == EngineEventKind.anchor &&
        (e.anchor?.isAlarm ?? false) &&
        tAlarm == null) {
      tAlarm = sw.elapsedMilliseconds;
      done.complete();
    }
  });
  api.armAnchor(start, 30.0);
  sw.start();
  api.setSimulator(const SimConfigDto(start: start, sogKn: 30, cogDeg: 90));
  var timedOut = false;
  await done.future.timeout(
    const Duration(seconds: 30),
    onTimeout: () => timedOut = true,
  );
  await sub.cancel();
  final out = <String, dynamic>{
    'label': label,
    'first_sim_fix_ms': tFirst,
    'alarm_ms': tAlarm,
    'timed_out': timedOut,
    'alarm_after_first_fix_ms': (tAlarm != null && tFirst != null)
        ? tAlarm! - tFirst!
        : null,
    'alarm_kind': api.anchorState().kind.name,
  };
  _log('alarm run ${jsonEncode(out)}');
  return out;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  setUpAll(() async {
    final info = await k('info');
    _cores = info['cores'] as int;
    _workers = _cores < 2 ? 2 : _cores;
    _probe = await k('probeJit', {'force': false});
    _log('jit probe ${jsonEncode(_probe)}');
    final prep = await k('prepare');
    _dir = prep['dir'] as String;
    final ext = await getExternalStorageDirectory();
    _ext = ext!.path;
    File('$_ext/spike_info.json')
        .writeAsStringSync(jsonEncode({'info': info, 'prepare': prep}));
    _log('info ${jsonEncode(info)} prepare ${jsonEncode(prep)}');
  });

  tearDown(() async {
    await stopHost();
  });

  const long = Timeout(Duration(minutes: 8));

  test('check1_isolated_service_starts_and_jit_runs', timeout: long, () async {
    await check(
      1,
      'isolated service starts, loads its .so, Cranelift runs spin(10)',
      (r, ensure, nm) async {
        final info = await k('info');
        r['device'] = info;
        final b = await startHost();
        r['bind'] = b;
        final uid = b['uid'] as int;
        // Isolated uids are 99000-99999 (AID_ISOLATED_START).
        ensure(
          _probe['cranelift_ok'] == true,
          'JIT probe failed: ${_probe['probe_error']}',
        );
        ensure(uid >= 90000, 'host uid $uid is not an isolated uid');
        final l = await load('spike.c1', 'spike-probe');
        r['load'] = l;
        ensure(l['ok'] == true, 'load failed: $l');
        final c = await cmd('spike.c1', 'spin', {'ms': 10});
        r['spin10'] = c;
        ensure(c['kind'] == 'done', 'spin(10) did not return: $c');
      },
    );
  });

  test(
    'check2_epoch_stops_spin_within_100ms_of_deadline',
    timeout: long,
    () async {
      await check(
        2,
        'epoch interruption stops spin(60000) within 100 ms of the deadline',
        (r, ensure, nm) async {
          await startHost();
          const quick = 500;
          final over = <double>[];
          for (var i = 0; i < 3; i++) {
            final id = 'spike.c2.$i';
            final l = await load(id, 'spike-probe', quickMs: quick);
            ensure(l['ok'] == true, 'load failed: $l');
            final c = await cmd(id, 'spin', {'ms': 60000}, waitMs: 8000);
            r['trial$i'] = c;
            ensure(
              c['kind'] == 'fault' && c['fault'] == 'Deadline',
              'trial $i: no deadline fault: $c',
            );
            over.add((c['took_ms'] as num).toDouble() - quick);
          }
          r['over_deadline_ms'] = over;
          r['worst_over_ms'] = over.reduce((a, b) => a > b ? a : b);
          ensure(
            (r['worst_over_ms'] as double) <= 100,
            'worst overshoot ${r['worst_over_ms']} ms > 100 ms',
          );
          final p = await rpc({'op': 'ping'});
          ensure(p['ok'] == true, 'host does not answer after the faults');
        },
      );
    },
  );

  test('check3_store_limits_stop_grow_600_at_512_mib', timeout: long, () async {
    await check(
      3,
      'StoreLimits stops grow(600) at a 512 MiB cap; the process lives',
      (r, ensure, nm) async {
        final b = await startHost();
        final pid = b['pid'];
        final l = await load(
          'spike.c3',
          'spike-probe',
          memMib: 512,
          quickMs: 30000,
        );
        ensure(l['ok'] == true, 'load failed: $l');
        final c = await cmd('spike.c3', 'grow', {'mib': 600}, waitMs: 40000);
        r['grow600'] = c;
        ensure(
          c['kind'] == 'fault' && c['fault'] == 'OutOfMemory',
          'no OutOfMemory fault: $c',
        );
        final p = await rpc({'op': 'ping'});
        r['ping_after'] = p;
        ensure(p['ok'] == true, 'host does not answer after the OOM trap');
        r['host_pid'] = pid;
        final m = await k('memory');
        r['memory_after'] = m;
      },
    );
  });

  test(
    'check4_trap_recoverable_abort_kills_only_host_and_app_rebinds',
    timeout: long,
    () async {
      await check(
        4,
        'trap() recoverable; abort() kills only :pluginhost; the app sees the death and re-binds',
        (r, ensure, nm) async {
          final b = await startHost();
          final l = await load('spike.c4', 'spike-probe');
          ensure(l['ok'] == true, 'load failed: $l');
          final t = await cmd('spike.c4', 'trap', {});
          r['trap'] = t;
          ensure(
            t['kind'] == 'fault' && t['fault'] == 'Trap',
            'trap() was not a Trap fault: $t',
          );
          final p1 = await rpc({'op': 'ping'});
          ensure(p1['ok'] == true, 'host dead after trap()');
          // The plugin is stopped for good after a trap; a fresh load works.
          await rpc({'op': 'unload', 'id': 'spike.c4'});
          final l2 = await load('spike.c4b', 'spike-probe');
          final s = await cmd('spike.c4b', 'spin', {'ms': 5});
          r['after_trap_spin'] = s;
          ensure(
            l2['ok'] == true && s['kind'] == 'done',
            'host unusable after trap()',
          );

          // The app process must survive the host's abort().
          final appPid = pid;
          final a = await k('abort');
          r['abort'] = a;
          ensure(
            a['died'] == true,
            'the app saw no binder death after abort()',
          );
          final dead = await rpc({'op': 'ping', 'wait_ms': 1500});
          ensure(dead['ok'] != true, 'host still answers after abort()');
          final t0 = DateTime.now();
          final again = await startHost();
          r['rebind_ms'] = DateTime.now().difference(t0).inMilliseconds;
          r['pid_before'] = b['pid'];
          r['pid_after'] = again['pid'];
          ensure(
            again['pid'] != b['pid'],
            'same pid after abort(): not a new process',
          );
          r['app_pid'] = appPid;
          final l3 = await load('spike.c4c', 'spike-probe');
          ensure(l3['ok'] == true, 'host does not load after re-bind');
          r['exit_reasons_after_abort'] = await k('exitReasons');
        },
      );
    },
  );

  test(
    'check5_anchor_alarm_on_time_under_host_stress',
    timeout: const Timeout(Duration(minutes: 15)),
    () async {
      await check(
        5,
        'anchor alarm within 2 s of a host-free run while the host is killed, frozen, spinning, flooding',
        (r, ensure, nm) async {
          final api = await openEngine();
          api.setBoatGps(true);

          // Host-free baseline: no service is bound.
          final base = <Map<String, dynamic>>[];
          for (var i = 0; i < 3; i++) {
            base.add(await alarmRun(api, 'baseline$i'));
          }
          r['baseline'] = base;
          final baseVals = [
            for (final b in base)
              if (b['alarm_after_first_fix_ms'] != null)
                (b['alarm_after_first_fix_ms'] as int).toDouble(),
          ];
          ensure(baseVals.length == 3, 'a baseline run raised no alarm');
          if (baseVals.length < 3) return;
          final baseline = _median(baseVals);
          r['baseline_median_ms'] = baseline;

          final conds = <String, dynamic>{};
          r['conditions'] = conds;
          void judge(String name, Map<String, dynamic> run) {
            final v = run['alarm_after_first_fix_ms'];
            run['baseline_median_ms'] = baseline;
            if (v == null) {
              run['verdict'] = 'FAIL: no alarm';
              ensure(false, '$name: no alarm raised');
              return;
            }
            final d = (v as int) - baseline;
            run['delta_ms'] = d;
            final ok = d.abs() <= 2000;
            run['verdict'] = ok
                ? 'PASS'
                : 'FAIL: ${d.toStringAsFixed(0)} ms from baseline';
            ensure(ok, '$name: alarm ${d.toStringAsFixed(0)} ms from baseline');
          }

          // 1. Host killed 10 times in a row (kill + re-bind, paced to span the run).
          {
            final stress = k('killCycles', {
              'n': 10,
              'mode': 0,
              'workers': _workers,
              'pace_ms': 900,
            });
            final run = await alarmRun(api, 'kill10');
            run['stress'] = await stress;
            conds['kill10'] = run;
            judge('kill10', run);
            await k('unbind');
          }

          // 2. Host frozen.
          {
            final b = await startHost();
            final run = <String, dynamic>{};
            final ext = await k('signal', {
              'sig': 19,
            }); // SIGSTOP from the app uid
            run['external_sigstop'] = ext;
            var method = ext['sent'] == true
                ? 'external SIGSTOP (Os.kill from the app uid)'
                : 'self SIGSTOP (host stops itself; the app uid may not signal an isolated uid)';
            if (ext['sent'] != true) {
              await k('selfStop');
            }
            run['method'] = method;
            final frozen = await rpc({'op': 'ping', 'wait_ms': 3000});
            run['ping_while_frozen'] = frozen;
            if (frozen['ok'] == true) {
              nm(
                'frozen: the host could not be frozen (it still answers Ping)',
              );
              conds['frozen'] = run;
            } else {
              final res = await alarmRun(api, 'frozen');
              res.addAll(run);
              res['host_pid'] = b['pid'];
              conds['frozen'] = res;
              judge('frozen', res);
            }
            await rpc({'op': 'close'});
            await k('unbind'); // the system kills the stopped process
          }

          // 3. Every worker spinning (jobs on workers-1, quick calls on the last).
          {
            await startHost();
            final run0 = <String, dynamic>{'workers': _workers};
            final jobs = <int>[];
            for (var i = 0; i < _workers - 1; i++) {
              final id = 'spike.c5.job$i';
              final l = await load(id, 'spike-probe');
              ensure(l['ok'] == true, 'spin: load failed $l');
              final s = await rpc({
                'op': 'call_start',
                'id': id,
                'cmd': 'spin',
                'job': true,
                'args': {
                  'ms': {'int': 3600000},
                },
              });
              jobs.add(s['call'] as int);
            }
            await load('spike.c5.quick', 'spike-probe', quickMs: 2000);
            var stop = false;
            var quickCalls = 0;
            final quickLoop = () async {
              while (!stop) {
                await cmd('spike.c5.quick', 'spin', {'ms': 1500}, waitMs: 5000);
                quickCalls++;
              }
            }();
            await Future<void>.delayed(const Duration(milliseconds: 500));
            final run = await alarmRun(api, 'spin_all_workers');
            run.addAll(run0);
            run['pong_while_spinning'] = await rpc({
              'op': 'ping',
              'wait_ms': 3000,
            });
            stop = true;
            run['quick_spin_calls'] = quickCalls;
            run['jobs_running'] = jobs.length;
            conds['spin'] = run;
            judge('spin', run);
            for (var i = 0; i < jobs.length; i++) {
              await rpc({
                'op': 'cancel',
                'id': 'spike.c5.job$i',
                'job': jobs[i],
              });
            }
            await quickLoop;
            await stopHost();
          }

          // 4. Host flooding 16 MB messages (the app decodes every frame).
          {
            await startHost(mode: 2);
            final before = await rpc({'op': 'flood_stats'});
            final run = await alarmRun(api, 'flood');
            final after = await rpc({'op': 'flood_stats'});
            run['flood_frames'] =
                (after['frames'] as int) - (before['frames'] as int);
            run['flood_mb'] =
                ((after['bytes'] as int) - (before['bytes'] as int)) / 1e6;
            conds['flood'] = run;
            ensure(
              (after['frames'] as int) > 3,
              'flood: the host sent (almost) nothing: $after',
            );
            judge('flood', run);
            await stopHost();
          }
        },
      );
    },
  );

  test('check6_isolated_process_has_no_files_network_or_location', timeout: long, () async {
    await check(
      6,
      'isolated process: no app files, cannot connect() out, no location',
      (r, ensure, nm) async {
        await startHost();
        final p = await k('probe');
        r['probe'] = p;
        final iso = p['isolated'] as Map<String, dynamic>;
        final app = p['control_app'] as Map<String, dynamic>;
        bool denied(Map<String, dynamic> m, String key) =>
            '${m[key]}'.startsWith('denied');
        bool failed(Map<String, dynamic> m, String key) =>
            '${m[key]}'.startsWith('failed');
        bool connected(Map<String, dynamic> m, String key) =>
            '${m[key]}'.startsWith('connected');
        // Files and location. Controls: the same code in the app process can
        // open its own files, so a refusal in the host means something.
        ensure(
          app['marker_open'] == 'ok',
          'control: the app cannot open its own file',
        );
        ensure(
          app['dbdir_list'] == 'ok',
          'control: the app cannot list its databases folder',
        );
        ensure(iso['uid'] != app['uid'], 'the host runs under the app uid');
        ensure(
          denied(iso, 'marker_open'),
          'host opened an app file: ${iso['marker_open']}',
        );
        ensure(
          denied(iso, 'dbdir_list'),
          'host listed /data/data/<pkg>/databases: ${iso['dbdir_list']}',
        );
        ensure(
          denied(iso, 'dbdir_open'),
          'host opened /data/data/<pkg>/databases: ${iso['dbdir_open']}',
        );
        ensure(
          iso['fine_location_permission'] == false,
          'host holds the location permission',
        );
        ensure(
          denied(iso, 'location_last_known'),
          'host read a location: ${iso['location_last_known']}',
        );
        // Network. A socket() that succeeds is not a failure (Android 12+
        // checks INTERNET when traffic is sent): record it, then require
        // connect() to fail, and the app's own listener to see nothing.
        r['socket_created_in_host'] = {
          'af_inet': iso['inet_socket'],
          'af_inet6': iso['inet6_socket'],
        };
        ensure(
          failed(iso, 'tcp_localhost'),
          '(a) host connected to the app listener on 127.0.0.1: ${iso['tcp_localhost']}',
        );
        ensure(
          p['listener_accepts_from_isolated_probe'] == 0,
          '(a) the app listener accepted ${p['listener_accepts_from_isolated_probe']} connection(s) during the host probe',
        );
        ensure(
          failed(iso, 'tcp_8_8_8_8_53'),
          '(b) host connected to 8.8.8.8:53: ${iso['tcp_8_8_8_8_53']}',
        );
        ensure(
          failed(iso, 'tcp_1_1_1_1_443'),
          '(b) host connected to 1.1.1.1:443: ${iso['tcp_1_1_1_1_443']}',
        );
        // Controls for the network part.
        ensure(
          connected(app, 'tcp_localhost'),
          'control: the app cannot connect to its own listener: ${app['tcp_localhost']}',
        );
        ensure(
          (p['listener_accepts_from_app_control'] as int) >= 1,
          'control: the listener saw no connection from the app',
        );
        if (!connected(app, 'tcp_8_8_8_8_53') &&
            !connected(app, 'tcp_1_1_1_1_443')) {
          nm(
            '(b) the app itself cannot reach a public IP on this device, so a refusal in the host proves nothing: ${app['tcp_8_8_8_8_53']}; ${app['tcp_1_1_1_1_443']}',
          );
        }
      },
    );
  });

  test(
    'check7_16mb_message_round_trips_over_the_passed_socket',
    timeout: long,
    () async {
      await check(7, 'a 16 MB message round-trips over the passed socket', (
        r,
        ensure,
        nm,
      ) async {
        await startHost(mode: 1);
        final e16 = await rpc({'op': 'echo', 'bytes': 16000000});
        r['echo_16mb_protocol'] = e16;
        ensure(
          e16['ok'] == true,
          '16 MB protocol frame did not come back equal: $e16',
        );
        final raw16 = await rpc({'op': 'echo_raw', 'bytes': 16000000});
        r['echo_16mb_raw'] = raw16;
        ensure(
          raw16['ok'] == true,
          '16 MB raw frame did not come back equal: $raw16',
        );
      });
    },
  );

  test(
    'check8_record_write_file_through_passed_directory',
    timeout: long,
    () async {
      await check(8, 'write-file through the passed directory fd', (
        r,
        ensure,
        nm,
      ) async {
        for (final mode in const [448, 511]) {
          // 448 = 0700 (as the app made it), 511 = 0777 (to separate mode bits from SELinux).
          final m = <String, dynamic>{'dir_mode_octal': mode.toRadixString(8)};
          r['mode_${mode.toRadixString(8)}'] = m;
          await k('setDirMode', {'mode': mode});
          m['binder_fd_openat_and_procfd'] = await k('binderDirTest');
          await startHost();
          final d = await k('openDirFd');
          final fd = d['fd'] as int;
          final l = await load('spike.c8.$mode', 'spike-probe', dataFd: fd);
          m['load_with_dir_over_socket'] = l;
          if (l['ok'] == true) {
            m['guest_write_file'] = await cmd('spike.c8.$mode', 'write-file', {
              'name': 'spike-guest.txt',
            });
          }
          m['files_in_dir_after'] = (await k('listDir'))['files'];
          await k('closeFd', {'fd': fd});
          await stopHost();
        }
      });
    },
  );

  test('check9_record_host_memory_visibility', timeout: long, () async {
    await check(
      9,
      'can the app read the host memory (VmRSS, Debug, ActivityManager)',
      (r, ensure, nm) async {
        await startHost();
        r['idle_host'] = await k('memory');
        final l = await load(
          'spike.c9',
          'spike-probe',
          memMib: 512,
          quickMs: 30000,
        );
        ensure(l['ok'] == true, 'load failed');
        await cmd('spike.c9', 'grow', {'mib': 64}, waitMs: 30000);
        r['after_64mib_grow'] = await k('memory');
      },
    );
  });

  test('check10_record_exit_reasons', timeout: long, () async {
    await check(10, 'exit reasons for killed and aborted host processes', (
      r,
      ensure,
      nm,
    ) async {
      r['exit_reasons'] = await k('exitReasons');
    });
  });

  test('check11_record_16kb_page_build', timeout: long, () async {
    await check(11, '.so linked with max-page-size=16384 loads', (
      r,
      ensure,
      nm,
    ) async {
      final info = await k('info');
      r['device'] = info;
      final b = await startHost();
      r['host_started_with_16kb_linked_so'] = b['started'];
      ensure(b['started'] == true, 'host library did not start');
      r['apk'] = await k('apkInfo');
      r['note'] = 'Test Lab arm devices may use 4 KB pages (page_size above); the LOAD alignment is checked in CI with llvm-readelf.';
    });
  });

  test(
    'check12_record_numbers',
    timeout: const Timeout(Duration(minutes: 20)),
    () async {
      await check(
        12,
        'numbers: size, compile time, idle RSS, round trips, route-loop',
        (r, ensure, nm) async {
          r['apk'] = await k('apkInfo');
          // Compile times and idle RSS (Cranelift host).
          await startHost();
          r['idle_host_before_load'] = await k('memory');
          for (final name in const [
            'spike-probe',
            'spike-big5',
            'spike-big10',
          ]) {
            final l = await load('spike.c12.$name', name, quickMs: 30000);
            r['compile_$name'] = l;
            final f = File(wasm(name));
            r['size_$name'] = f.lengthSync();
          }
          r['host_after_loads'] = await k('memory');
          // route-loop, Cranelift.
          await load('spike.c12.route', 'spike-probe', quickMs: 600000);
          for (final n in const [1000000, 10000000]) {
            r['route_loop_cranelift_$n'] = await cmd(
              'spike.c12.route',
              'route-loop',
              {'n': n},
              waitMs: 600000,
            );
          }
          await stopHost();
          // Transport, both ways.
          await startHost(mode: 1);
          for (final size in const [4000000, 16000000]) {
            r['echo_protocol_$size'] = await rpc({'op': 'echo', 'bytes': size});
            r['echo_raw_$size'] = await rpc({'op': 'echo_raw', 'bytes': size});
          }
        },
      );
    },
  );

  test(
    'check12b_record_10mb_compile',
    timeout: const Timeout(Duration(minutes: 15)),
    () async {
      await check(
        13,
        'compile of the 10 MB component: hang, slow or out of memory',
        label: '12b',
        (r, ensure, nm) async {
          final b = await startHost();
          r['host_pid'] = b['pid'];
          r['memory_before'] = await k('memory');
          r['wasm_bytes'] = File(wasm('spike-big10')).lengthSync();
          final t0 = DateTime.now();
          final l = await rpc({
            'op': 'load',
            'id': 'spike.c12b',
            'path': wasm('spike-big10'),
            'mem_mib': 128,
            'quick_ms': 30000,
            'init_ms': 60000,
            'wait_ms': 600000,
          });
          r['load'] = l;
          r['load_wall_ms'] = DateTime.now().difference(t0).inMilliseconds;
          r['memory_after'] = await k('memory');
          final p = await rpc({'op': 'ping', 'wait_ms': 3000});
          r['host_alive_after'] = p['ok'] == true;
          // Loaded, or was the reply lost? A call tells.
          r['spin_after_load'] = await cmd('spike.c12b', 'spin', {
            'ms': 5,
          }, waitMs: 20000);
          r['exit_reasons'] = await k('exitReasons');
        },
      );
    },
  );

  test('check14_plugins_off_when_jit_probe_fails', timeout: long, () async {
    await check(
      14,
      'forced JIT probe failure: no host starts, the notice is recorded, the anchor alarm is still on time',
      label: '14',
      (r, ensure, nm) async {
        final api = await openEngine();
        final base = <double>[];
        for (var i = 0; i < 3; i++) {
          final run = await alarmRun(api, 'baseline$i');
          r['baseline$i'] = run;
          final v = run['alarm_after_first_fix_ms'];
          if (v != null) base.add((v as int).toDouble());
        }
        ensure(base.length == 3, 'a baseline run raised no alarm');
        // The debug flag makes the probe in :jitprobe fail.
        final forced = await k('probeJit', {'force': true});
        try {
          r['forced_probe'] = forced;
          ensure(forced['cranelift_ok'] == false, 'the forced probe passed');
          // What the app shows: exactly this text, once.
          r['notice'] = forced['notice'];
          ensure(
            forced['notice'] == pluginsOffNotice,
            'notice is not "$pluginsOffNotice": ${forced['notice']}',
          );
          // No plugin host starts.
          final b = await k('bind', {'mode': 0, 'workers': _workers});
          r['bind_attempt'] = b;
          ensure(
            b['error'] != null && b['host_started'] == false,
            'a host was started although plugins are off: $b',
          );
          final info = await k('hostInfo');
          r['host_info_after_refusal'] = info;
          ensure(info['error'] != null, 'a host service is bound: $info');
          // The alarm does not care.
          final run = await alarmRun(api, 'plugins_off');
          r['alarm_with_plugins_off'] = run;
          final v = run['alarm_after_first_fix_ms'];
          ensure(v != null, 'no alarm with plugins off');
          if (v != null && base.length == 3) {
            final d = (v as int) - _median(base);
            r['delta_ms'] = d;
            ensure(
              d.abs() <= 2000,
              'alarm ${d.toStringAsFixed(0)} ms from baseline',
            );
          }
        } finally {
          // Later tests need the real probe result back.
          _probe = await k('probeJit', {'force': false});
        }
      },
    );
  });
}

/// A completer that may be completed once; `future` is void.
class Completer2 {
  final _c = Completer<void>();
  Future<void> get future => _c.future;
  void complete() {
    if (!_c.isCompleted) _c.complete();
  }
}
