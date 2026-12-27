// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_chart_import_platform.dart';
import 'fakes/fake_engine_api.dart';

PickedFile _f(String rel, int size) =>
    PickedFile(relPath: rel, docUri: 'doc://$rel', size: size, modifiedMs: 1);

ImportPlanDto _plan(List<PickedFile> fs, {bool fits = true, int free = 9000}) =>
    ImportPlanDto(
      id: 'imp1',
      dest: '/data/Charts/Maps',
      files: [
        for (final f in fs)
          SourceEntryDto(
            relPath: f.relPath,
            size: f.size,
            modifiedMs: f.modifiedMs,
            docUri: 'doc://x',
          ),
      ],
      sources: Uint32List.fromList([for (var i = 0; i < fs.length; i++) i]),
      skipped: 0,
      bytes: BigInt.from(fs.fold<int>(0, (a, f) => a + f.size)),
      totalBytes: BigInt.from(fs.fold<int>(0, (a, f) => a + f.size)),
      doneFiles: 0,
      freeBytes: BigInt.from(free),
      needsBytes: BigInt.zero,
      fits: fits,
      update: false,
    );

void main() {
  late FakeEngineApi api;
  late FakeChartImportPlatform platform;
  late ChartImportController c;
  var clock = DateTime(2026, 12, 23);

  final files = [_f('a.kap', 100), _f('b/c.kap', 300)];

  setUp(() {
    api = FakeEngineApi();
    platform = FakeChartImportPlatform()..listing = files;
    api.nextPlan = _plan(files);
    clock = DateTime(2026, 12, 23);
    c = ChartImportController(api: api, platform: platform, now: () => clock);
  });
  tearDown(() async {
    c.dispose();
    await api.close();
  });

  test('prepare clears a stale import, plans, and waits in checking', () async {
    expect(await c.prepare(const ImportFolder()), ChartImportPrepare.ready);
    expect(c.state, ChartImportState.checking);
    expect(api.importCalls.first, 'importAbortOpen');
    expect(api.importCalls[1], 'importPlan /data/Charts Maps');
    expect(c.plan!.id, 'imp1');
    expect(platform.calls, contains('pickTree'));
  });

  test('backing out of the picker leaves nothing', () async {
    platform.tree = null;
    expect(
      await c.prepare(const ImportFolder()),
      ChartImportPrepare.pickerCancelled,
    );
    expect(c.state, ChartImportState.idle);
    expect(api.importCalls.where((e) => e.startsWith('importPlan')), isEmpty);
  });

  test('an unknown size is reported, not planned', () async {
    api.planError = const BridgeError(
      kind: BridgeErrorKind.importBadFile,
      message: 'Size unknown: a.kap',
    );
    expect(await c.prepare(const ImportFolder()), ChartImportPrepare.failed);
    expect(c.state, ChartImportState.failed);
    expect(c.plan, isNull);
    expect(c.result!.message, 'Size unknown: a.kap');
  });

  test('loop_commits_after_last_file', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(api.importCalls.skip(2), [
      'importFile 0',
      'importFile 1',
      'importCommit',
    ]);
    expect(platform.calls.where((e) => e.startsWith('openFd')), [
      'openFd doc://a.kap',
      'openFd doc://b/c.kap',
    ]);
    expect(api.fdsGiven, platform.fdsOpened);
    expect(c.state, ChartImportState.done);
    expect(c.result!.files, 2);
    expect(c.result!.bytes, 400);
  });

  test('open_fd_error_aborts_and_names_file', () async {
    platform.openErrors['doc://b/c.kap'] = const ChartImportPlatformError(
      'open_failed',
      'No such file',
    );
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.failed);
    expect(c.result!.failedFiles, ['b/c.kap']);
    expect(c.result!.message, 'b/c.kap: No such file');
    expect(api.importCalls, contains('importAbort'));
    expect(api.importCalls, isNot(contains('importCommit')));
  });

  test('a copy error aborts and names the file', () async {
    api.importFileErrors[0] = const BridgeError(
      kind: BridgeErrorKind.importBadFile,
      message: 'a.kap: read failed',
    );
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.failed);
    expect(c.result!.failedFiles, ['a.kap']);
    expect(c.result!.message, 'a.kap: read failed');
    expect(api.importCalls.last, 'importAbort');
  });

  test('cancel while copying ends cancelled, not failed', () async {
    api.onImportFile = (id, i, fd) async {
      if (i == 0) {
        await c.cancel();
        throw const BridgeError(
          kind: BridgeErrorKind.importCancelled,
          message: 'cancelled',
        );
      }
    };
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.cancelled);
    expect(c.result!.failedFiles, isEmpty);
    expect(api.importCalls, contains('importCancel'));
    expect(api.importCalls.last, 'importAbort');
  });

  test(
    'cancel between openFd and importFile still hands over the fd',
    () async {
      platform.onOpen = (_) => c.cancel();
      api.onImportFile = (id, i, fd) async => throw const BridgeError(
        kind: BridgeErrorKind.importCancelled,
        message: 'cancelled',
      );
      await c.prepare(const ImportFolder());
      await c.begin();
      expect(c.state, ChartImportState.cancelled);
      expect(api.fdsGiven, platform.fdsOpened);
      expect(api.fdsGiven, hasLength(1));
      expect(api.importCalls, isNot(contains('importFile 1')));
    },
  );

  test('cancel before the next file stops without opening it', () async {
    api.onImportFile = (id, i, fd) => c.cancel();
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.cancelled);
    expect(platform.fdsOpened, hasLength(1));
    expect(api.fdsGiven, platform.fdsOpened);
  });

  test('no room mid-copy goes back to the check with a fresh plan', () async {
    api.importFileErrors[0] = const BridgeError(
      kind: BridgeErrorKind.importNoRoom,
      message: 'not enough free space',
    );
    await c.prepare(const ImportFolder());
    api.nextPlan = _plan(files, fits: false, free: 100);
    await c.begin();
    expect(c.state, ChartImportState.checking);
    expect(c.plan!.fits, isFalse);
    expect(api.importCalls, contains('importAbort'));
  });

  test('a non-bridge error from importFile still names the file', () async {
    api.onImportFile = (id, i, fd) async => throw StateError('boom');
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.failed);
    expect(c.result!.failedFiles, ['a.kap']);
    expect(api.importCalls.last, 'importAbort');
  });

  test('a commit error is a failure', () async {
    api.commitError = const BridgeError(
      kind: BridgeErrorKind.importFailed,
      message: 'Could not move into Charts',
    );
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.failed);
    expect(c.result!.message, 'Could not move into Charts');
  });

  test('second_import_refused_while_one_runs', () async {
    final gate = Completer<void>();
    api.onImportFile = (id, i, fd) => gate.future;
    await c.prepare(const ImportFolder());
    final running = c.begin();
    await pumpEventQueue();
    expect(c.state, ChartImportState.copying);
    expect(await c.prepare(const ImportFiles()), ChartImportPrepare.busy);
    expect(c.state, ChartImportState.copying);
    gate.complete();
    await running;
    expect(c.state, ChartImportState.done);
  });

  test('a second prepare is refused while one waits in the check', () async {
    await c.prepare(const ImportFolder());
    expect(await c.prepare(const ImportFiles()), ChartImportPrepare.busy);
  });

  test('discard throws the plan away', () async {
    await c.prepare(const ImportFolder());
    await c.discard();
    expect(c.state, ChartImportState.idle);
    expect(api.importCalls.last, 'importAbort');
  });

  test('begin is refused when the plan does not fit', () async {
    api.nextPlan = _plan(files, fits: false, free: 10);
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.checking);
    expect(api.importCalls, isNot(contains('importFile 0')));
  });

  test('update asks the picker to open at the old source', () async {
    api.nextPlan = _plan(files);
    await c.prepare(
      UpdateSet(
        LibrarySetDto(
          path: '/data/Charts/Maps',
          name: 'Maps',
          bytes: BigInt.zero,
          source: 'content://tree/maps',
        ),
      ),
    );
    expect(platform.calls.first, 'pickTree content://tree/maps');
    expect(api.importCalls[1], 'importUpdatePlan /data/Charts Maps');
  });

  test('two picked files with one name each open their own file', () async {
    platform.files = const [
      PickedFile(relPath: 'a.kap', docUri: 'doc://one', size: 5, modifiedMs: 1),
      PickedFile(relPath: 'a.kap', docUri: 'doc://two', size: 6, modifiedMs: 1),
    ];
    // The engine numbers the second; `sources` says which pick each is.
    api.nextPlan = ImportPlanDto(
      id: 'imp1',
      dest: '/data/Charts/Imported files',
      files: const [
        SourceEntryDto(
          relPath: 'a.kap',
          size: 5,
          modifiedMs: 1,
          docUri: 'doc://x',
        ),
        SourceEntryDto(
          relPath: 'a (2).kap',
          size: 6,
          modifiedMs: 1,
          docUri: 'doc://y',
        ),
      ],
      sources: Uint32List.fromList([0, 1]),
      skipped: 0,
      bytes: BigInt.from(11),
      totalBytes: BigInt.from(11),
      doneFiles: 0,
      freeBytes: BigInt.from(9000),
      needsBytes: BigInt.zero,
      fits: true,
      update: false,
    );
    await c.prepare(const ImportFiles());
    await c.begin();
    expect(c.state, ChartImportState.done);
    expect(platform.calls.where((x) => x.startsWith('openFd')), [
      'openFd doc://one',
      'openFd doc://two',
    ]);
  });

  test(
    'a planned file that is not one of the picks stops the import',
    () async {
      api.nextPlan = ImportPlanDto(
        id: 'imp1',
        dest: '/data/Charts/Maps',
        files: const [
          SourceEntryDto(
            relPath: 'a.kap',
            size: 1,
            modifiedMs: 1,
            docUri: 'doc://x',
          ),
        ],
        sources: Uint32List.fromList([7]),
        skipped: 0,
        bytes: BigInt.one,
        totalBytes: BigInt.one,
        doneFiles: 0,
        freeBytes: BigInt.from(9000),
        needsBytes: BigInt.zero,
        fits: true,
        update: false,
      );
      await c.prepare(const ImportFolder());
      await c.begin();
      expect(c.state, ChartImportState.failed);
      expect(c.result!.failedFiles, ['a.kap']);
      expect(platform.calls.where((x) => x.startsWith('openFd')), isEmpty);
      expect(api.importCalls, contains('importAbort'));
    },
  );

  test('single files go to the files plan', () async {
    platform.files = [_f('x.kap', 5)];
    await c.prepare(const ImportFiles());
    expect(api.importCalls[1], 'importFilesPlan /data/Charts');
    expect(c.sourceName, isNull);
  });

  group('time left', () {
    test('time_left_from_recent_rate', () async {
      final gate = Completer<void>();
      api.onImportFile = (id, i, fd) => i == 0 ? gate.future : Future.value();
      await c.prepare(const ImportFolder());
      final running = c.begin();
      await pumpEventQueue();
      expect(c.timeLeft, isNull);
      // 10 bytes/s: 400 bytes total.
      for (var s = 0; s <= 2; s++) {
        clock = DateTime(2026, 12, 23, 0, 0, s);
        api.emitImportProgress('imp1', s * 10, 400);
        await pumpEventQueue();
      }
      expect(c.timeLeft, isNull, reason: 'under 3 s of data');
      clock = DateTime(2026, 12, 23, 0, 0, 4);
      api.emitImportProgress('imp1', 40, 400);
      await pumpEventQueue();
      expect(c.timeLeft, const Duration(seconds: 36));
      expect(c.bytesDone, 40);
      expect(c.fraction, closeTo(0.1, 1e-9));
      // The speed doubles; only the last 10 s count.
      clock = DateTime(2026, 12, 23, 0, 0, 20);
      api.emitImportProgress('imp1', 40 + 320, 400);
      await pumpEventQueue();
      expect(c.timeLeft, const Duration(seconds: 2));
      gate.complete();
      await running;
      expect(c.timeLeft, isNull);
    });

    test('progress of another import is ignored', () async {
      final gate = Completer<void>();
      api.onImportFile = (id, i, fd) => gate.future;
      await c.prepare(const ImportFolder());
      final running = c.begin();
      await pumpEventQueue();
      api.emitImportProgress('other', 300, 400);
      await pumpEventQueue();
      expect(c.bytesDone, 0);
      gate.complete();
      await running;
    });
  });

  test('sizes read as MB under 1 GB, else GB with one decimal', () {
    expect(formatBytes(0), '0 MB');
    expect(formatBytes(500), '<1 MB');
    expect(formatBytes(412345678), '412 MB');
    expect(formatBytes(999000000), '999 MB');
    expect(formatBytes(999499999), '999 MB');
    expect(formatBytes(999500000), '1.0 GB');
    expect(formatBytes(1400000000), '1.4 GB');
    expect(formatBytes(12000000000), '12.0 GB');
  });

  test('time left reads in minutes', () {
    expect(
      formatTimeLeft(const Duration(seconds: 20)),
      'Less than a minute left',
    );
    expect(
      formatTimeLeft(const Duration(seconds: 59)),
      'Less than a minute left',
    );
    expect(formatTimeLeft(const Duration(minutes: 3)), 'About 3 min left');
    expect(formatTimeLeft(const Duration(seconds: 200)), 'About 3 min left');
  });
}
