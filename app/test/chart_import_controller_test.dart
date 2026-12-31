// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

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

ImportStateDto _state({
  required bool running,
  int done = 0,
  int total = 400,
  String source = 'content://tree/maps',
}) => ImportStateDto(
  id: 'imp1',
  name: 'Maps',
  running: running,
  bytesDone: BigInt.from(done),
  bytesTotal: BigInt.from(total),
  filesDone: 1,
  filesTotal: 2,
  source: source,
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

  test('prepare plans and waits in checking', () async {
    expect(await c.prepare(const ImportFolder()), ChartImportPrepare.ready);
    expect(c.state, ChartImportState.checking);
    expect(api.importCalls, ['importPlan /data/Charts Maps']);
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

  test('beginStartsServiceNotLoop', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.copying);
    expect(api.importCalls, [
      'importPlan /data/Charts Maps',
      'importStart imp1',
    ]);
    expect(platform.calls.where((e) => e.startsWith('startImport')), [
      'startImport imp1 Maps',
    ]);
    // No file is opened or copied from Dart.
    expect(platform.calls.where((e) => e.startsWith('openFd')), isEmpty);
    expect(platform.fdsOpened, isEmpty);
  });

  group('notification permission', () {
    test(
      'is asked once when an import begins, and the import starts',
      () async {
        var asked = 0;
        // A dialog nobody answers: the import must not wait for it.
        final never = Completer<void>();
        c.dispose();
        c = ChartImportController(
          api: api,
          platform: platform,
          askNotifications: () {
            asked++;
            return never.future;
          },
        );
        await c.prepare(const ImportFolder());
        expect(asked, 0);
        await c.begin();
        expect(asked, 1);
        expect(c.state, ChartImportState.copying);
        expect(platform.calls, contains('startImport imp1 Maps'));
      },
    );

    test('a refusal or a failure does not stop the import', () async {
      c.dispose();
      c = ChartImportController(
        api: api,
        platform: platform,
        askNotifications: () async => throw StateError('no dialog'),
      );
      await c.prepare(const ImportFolder());
      await c.begin();
      await pumpEventQueue();
      expect(c.state, ChartImportState.copying);
      expect(platform.calls, contains('startImport imp1 Maps'));
    });
  });

  test('progressAndEndFromEvents', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    api.emitImportProgress('imp1', 100, 400);
    await pumpEventQueue();
    expect(c.bytesDone, 100);
    expect(c.fraction, closeTo(0.25, 1e-9));
    api.emitImportEnded('imp1', done: true, dest: '/data/Charts/Maps');
    await pumpEventQueue();
    expect(c.state, ChartImportState.done);
    expect(c.result!.files, 2);
    expect(c.result!.bytes, 400);
    expect(platform.calls, contains('releaseGrants'));
  });

  test('a cancelled end releases the grants and says cancelled', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    await c.cancel();
    expect(api.importCalls.last, 'importCancel');
    // Cancel waits for the end: nothing changes before it.
    expect(c.state, ChartImportState.copying);
    api.emitImportEnded('imp1', cancelled: true);
    await pumpEventQueue();
    expect(c.state, ChartImportState.cancelled);
    expect(platform.calls, contains('releaseGrants'));
  });

  test('a stop with a reason is stopped with the message', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    api.emitImportProgress('imp1', 100, 400);
    api.emitImportEnded('imp1', why: 'b/c.kap: read failed');
    await pumpEventQueue();
    expect(c.state, ChartImportState.stopped);
    expect(c.result!.message, 'b/c.kap: read failed');
    expect(c.stopWhy, 'b/c.kap: read failed');
    expect(c.stoppedBytesDone, 100);
    expect(c.stoppedBytesTotal, 400);
    // The copy and the permission are kept.
    expect(platform.calls, isNot(contains('releaseGrants')));
    expect(api.importCalls, isNot(contains('importDiscard imp1')));
    expect(api.importCalls, isNot(contains('importAbort')));
  });

  test('a stop nobody caused is stopped with no reason', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    api.emitImportEnded('imp1');
    await pumpEventQueue();
    expect(c.state, ChartImportState.stopped);
    expect(c.stopWhy, isNull);
    expect(c.result!.message, isNull);
  });

  test('an end is handled once, whichever signal comes first', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    var changes = 0;
    c.addListener(() => changes++);
    platform.emitEnded('imp1', 'done');
    await pumpEventQueue();
    expect(c.state, ChartImportState.done);
    final after = changes;
    api.emitImportEnded('imp1', done: true);
    platform.emitEnded('imp1', 'stopped\tlate');
    await pumpEventQueue();
    expect(c.state, ChartImportState.done);
    expect(changes, after);
    expect(
      platform.calls.where((e) => e.startsWith('releaseGrants')),
      hasLength(1),
    );
  });

  test('the service word carries the reason after a tab', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    platform.emitEnded('imp1', 'stopped\ta.kap: disk full');
    await pumpEventQueue();
    expect(c.state, ChartImportState.stopped);
    expect(c.stopWhy, 'a.kap: disk full');
  });

  test('an end for another import is ignored', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    api.emitImportEnded('other', done: true);
    platform.emitEnded('other', 'cancelled');
    await pumpEventQueue();
    expect(c.state, ChartImportState.copying);
  });

  test('refusedServiceFails', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    platform.emitRefused('Android refused the import service: no');
    await pumpEventQueue();
    expect(c.state, ChartImportState.failed);
    expect(c.result!.message, 'Android refused the import service: no');
    // The job was stopped by the service; its end is not ours any more.
    api.emitImportEnded('imp1');
    await pumpEventQueue();
    expect(c.state, ChartImportState.failed);
    expect(api.importCalls, isNot(contains('importCancel')));
    expect(
      api.importCalls.where((e) => e.startsWith('importDiscard')),
      isEmpty,
    );
    // After the message is read, the stopped import is found again.
    api.state = _state(running: false);
    c.dismiss();
    await pumpEventQueue();
    expect(c.state, ChartImportState.stopped);
  });

  test(
    'a start the engine refuses fails and never cancels or discards',
    () async {
      api.startError = const BridgeError(
        kind: BridgeErrorKind.importBusy,
        message: 'Another import is running.',
      );
      await c.prepare(const ImportFolder());
      await c.begin();
      expect(c.state, ChartImportState.failed);
      expect(c.result!.message, 'Another import is running.');
      expect(
        api.importCalls.where((e) => e != 'importState').last,
        'importAbort',
      );
      expect(api.importCalls, isNot(contains('importCancel')));
      expect(
        api.importCalls.where((e) => e.startsWith('importDiscard')),
        isEmpty,
      );
      expect(platform.calls.where((e) => e.startsWith('startImport')), isEmpty);
    },
  );

  test('a service call that fails stops the job, never cancels it', () async {
    platform.startError = const ChartImportPlatformError(
      'no_picker',
      'Importing needs Android.',
    );
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.failed);
    expect(c.result!.message, 'Importing needs Android.');
    expect(api.importCalls, contains('importStop'));
    expect(api.importCalls, isNot(contains('importCancel')));
    expect(api.importCalls, isNot(contains('importAbort')));
    expect(
      api.importCalls.where((e) => e.startsWith('importDiscard')),
      isEmpty,
    );
  });

  test('dispose leaves a running import alone', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    final calls = api.importCalls.length;
    c.dispose();
    expect(api.importCalls.length, calls);
    // tearDown disposes again: a second dispose is not an error.
    c = ChartImportController(api: api, platform: platform);
  });

  group('load', () {
    test('loadShowsRunningImportAfterRestart', () async {
      api.state = _state(running: true, done: 100, total: 400);
      await c.load();
      expect(c.state, ChartImportState.copying);
      expect(c.sourceName, 'Maps');
      expect(c.bytesDone, 100);
      expect(c.bytesTotal, 400);
      // Its end, from the engine, finishes it.
      api.emitImportEnded('imp1', done: true);
      await pumpEventQueue();
      expect(c.state, ChartImportState.done);
      expect(c.result!.files, 2);
    });

    test('loadShowsStoppedImport', () async {
      api.state = _state(running: false, done: 100, total: 400);
      await c.load();
      expect(c.state, ChartImportState.stopped);
      expect(c.stoppedBytesDone, 100);
      expect(c.stoppedBytesTotal, 400);
      expect(c.sourceName, 'Maps');
      expect(c.busy, isFalse);
      // Reading a result must not clear it.
      c.dismiss();
      expect(c.state, ChartImportState.stopped);
    });

    test('load with nothing running leaves idle', () async {
      await c.load();
      expect(c.state, ChartImportState.idle);
    });

    test('load again after the import went away goes idle', () async {
      api.state = _state(running: false);
      await c.load();
      api.state = null;
      await c.load();
      expect(c.state, ChartImportState.idle);
    });

    test('load does not disturb a check', () async {
      await c.prepare(const ImportFolder());
      api.state = _state(running: true);
      await c.load();
      expect(c.state, ChartImportState.checking);
    });
  });

  group('fix round 1', () {
    test('resumeAfterReopenOntoRunningImportThatStopped', () async {
      api.state = _state(running: true, done: 100, total: 400);
      await c.load();
      api.emitImportEnded('imp1', why: 'a.kap: disk full');
      await pumpEventQueue();
      expect(c.state, ChartImportState.stopped);
      platform.calls.clear();
      api.resumePlan = _plan(files);
      await c.resume();
      expect(platform.calls.first, 'listTree content://tree/maps');
      expect(c.state, ChartImportState.copying);
    });

    test('resumeOfStoppedFilesImport', () async {
      platform.files = [_f('a.kap', 100), _f('b.kap', 300)];
      api.nextPlan = _plan(files);
      await c.prepare(const ImportFiles());
      await c.begin();
      api.emitImportEnded('imp1', why: 'disk full');
      await pumpEventQueue();
      expect(c.state, ChartImportState.stopped);
      platform.calls.clear();
      api.importCalls.clear();
      api.stoppedEntries = [
        const SourceEntryDto(
          relPath: 'a.kap',
          size: 100,
          modifiedMs: 1,
          docUri: 'doc://a',
        ),
        const SourceEntryDto(
          relPath: 'b.kap',
          size: 300,
          modifiedMs: 1,
          docUri: 'doc://b',
        ),
      ];
      platform.unreadable.add('doc://b');
      api.resumePlan = _plan(files);
      await c.resume();
      // No picker; the gone file is left out of the listing.
      expect(platform.calls, [
        'statFiles doc://a,doc://b',
        'startImport imp1 Maps',
      ]);
      expect(api.importCalls, [
        'importStoppedEntries imp1',
        'importResumePlan imp1',
        'importStart imp1',
      ]);
      final sent = api.planCalls.last.$2;
      expect(sent.map((e) => e.relPath), ['a.kap']);
      expect(sent.single.docUri, 'doc://a');
      expect(sent.single.size, 7, reason: 'size as the provider says now');
      expect(c.state, ChartImportState.copying);
    });

    test(
      'a files import with nothing readable stays stopped with a message',
      () async {
        api.state = _state(running: false, source: '');
        await c.load();
        api.stoppedEntries = [
          const SourceEntryDto(
            relPath: 'a.kap',
            size: 100,
            modifiedMs: 1,
            docUri: 'doc://a',
          ),
        ];
        platform.unreadable.add('doc://a');
        api.importCalls.clear();
        await c.resume();
        expect(c.state, ChartImportState.stopped);
        expect(c.stopWhy, isNotNull);
        expect(api.importCalls, ['importStoppedEntries imp1']);
      },
    );

    test('loadReleasesGrantsWithoutStoppedImport', () async {
      await c.load();
      expect(platform.calls, ['releaseGrants']);
    });

    test('a stopped import keeps its grant', () async {
      api.state = _state(running: false);
      await c.load();
      expect(platform.calls, ['releaseGrants content://tree/maps']);
    });

    test('a stopped files import keeps its files grants', () async {
      api.state = _state(running: false, source: '');
      api.stoppedEntries = [
        const SourceEntryDto(
          relPath: 'a.kap',
          size: 1,
          modifiedMs: 1,
          docUri: 'doc://a',
        ),
      ];
      await c.load();
      expect(platform.calls, ['releaseGrants doc://a']);
    });

    test('loadKeepsAllGrantsWhileImportRuns', () async {
      // A resume with a re-picked folder reads from a tree the engine's
      // source does not name: nothing may be given back mid-copy.
      api.state = _state(running: true);
      await c.load();
      expect(
        platform.calls.where((e) => e.startsWith('releaseGrants')),
        isEmpty,
      );
    });

    test('backing out of a check gives the grant back', () async {
      await c.prepare(const ImportFolder());
      await c.discard();
      await pumpEventQueue();
      expect(platform.calls, contains('releaseGrants'));
    });

    test('a plan that fails gives the grant back', () async {
      api.planError = const BridgeError(
        kind: BridgeErrorKind.importBadFile,
        message: 'Size unknown: a.kap',
      );
      await c.prepare(const ImportFolder());
      await pumpEventQueue();
      expect(platform.calls, contains('releaseGrants'));
    });

    test('a start that fails gives the grant back', () async {
      api.startError = const BridgeError(
        kind: BridgeErrorKind.importBusy,
        message: 'busy',
      );
      await c.prepare(const ImportFolder());
      await c.begin();
      await pumpEventQueue();
      expect(platform.calls, contains('releaseGrants'));
    });

    group('a stopped files import keeps its file grants', () {
      setUp(() {
        // The engine has a stopped import this controller has not read yet.
        api.state = _state(running: false, source: '');
        api.stoppedEntries = [
          const SourceEntryDto(
            relPath: 'a.kap',
            size: 1,
            modifiedMs: 1,
            docUri: 'doc://a',
          ),
        ];
      });

      List<String> released() =>
          platform.calls.where((e) => e.startsWith('releaseGrants')).toList();

      test('when a new import fails to start (busy)', () async {
        api.startError = const BridgeError(
          kind: BridgeErrorKind.importBusy,
          message: 'busy',
        );
        await c.prepare(const ImportFolder());
        await c.begin();
        await pumpEventQueue();
        expect(c.state, ChartImportState.failed);
        expect(released(), ['releaseGrants doc://a']);
      });

      test('when a new plan fails', () async {
        api.planError = const BridgeError(
          kind: BridgeErrorKind.importBadFile,
          message: 'Size unknown: a.kap',
        );
        await c.prepare(const ImportFolder());
        await pumpEventQueue();
        expect(released(), ['releaseGrants doc://a']);
      });

      test('when the new check is backed out of', () async {
        await c.prepare(const ImportFolder());
        await c.discard();
        await pumpEventQueue();
        expect(released(), ['releaseGrants doc://a']);
      });
    });

    test(
      'a failed start gives back nothing while another import runs',
      () async {
        api.state = _state(running: true);
        api.startError = const BridgeError(
          kind: BridgeErrorKind.importBusy,
          message: 'busy',
        );
        await c.prepare(const ImportFolder());
        await c.begin();
        await pumpEventQueue();
        expect(
          platform.calls.where((e) => e.startsWith('releaseGrants')),
          isEmpty,
        );
      },
    );

    test('backing out of a resume check keeps the grant', () async {
      api.state = _state(running: false);
      await c.load();
      platform.calls.clear();
      api.resumePlan = _plan(files, fits: false, free: 10);
      await c.resume();
      await c.discard();
      expect(
        platform.calls.where((e) => e.startsWith('releaseGrants')),
        isEmpty,
      );
    });
  });

  group('stopped import', () {
    setUp(() async {
      api.state = _state(running: false, done: 100, total: 400);
      await c.load();
      platform.calls.clear();
      api.importCalls.clear();
    });

    test('prepareRefusedWhileStopped', () async {
      expect(await c.prepare(const ImportFolder()), ChartImportPrepare.busy);
      expect(c.state, ChartImportState.stopped);
      expect(api.importCalls, isEmpty);
      expect(platform.calls, isEmpty);
    });

    test('resumeListsAgainAndStarts', () async {
      api.resumePlan = _plan(files);
      await c.resume();
      expect(platform.calls.first, 'listTree content://tree/maps');
      expect(api.importCalls, ['importResumePlan imp1', 'importStart imp1']);
      expect(platform.calls.last, 'startImport imp1 Maps');
      expect(c.state, ChartImportState.copying);
      expect(api.planCalls.single.$2.map((e) => e.relPath), [
        'a.kap',
        'b/c.kap',
      ]);
    });

    test('resumeRepicksWhenPermissionGone', () async {
      platform.listError = const ChartImportPlatformError(
        'list_failed',
        'Maps: Permission Denial',
      );
      platform.listErrorOnce = true;
      platform.tree = const PickedTree(
        uri: 'content://tree/maps2',
        name: 'Maps',
      );
      api.resumePlan = _plan(files);
      // The journal's files are in the new folder: the same set.
      api.stoppedEntries = [
        for (final f in files)
          SourceEntryDto(
            relPath: f.relPath,
            size: f.size,
            modifiedMs: f.modifiedMs,
            docUri: f.docUri,
          ),
      ];
      await c.resume();
      expect(platform.calls, [
        'listTree content://tree/maps',
        'pickTree content://tree/maps',
        'listTree content://tree/maps2',
        'startImport imp1 Maps',
      ]);
      expect(c.state, ChartImportState.copying);
    });

    test(
      'a re-picked folder that is not the same one does not resume',
      () async {
        platform.listError = const ChartImportPlatformError(
          'list_failed',
          'Maps: Permission Denial',
        );
        platform.listErrorOnce = true;
        platform.tree = const PickedTree(
          uri: 'content://tree/holiday',
          name: 'Holiday',
        );
        // The new folder has none of the stopped import's files.
        platform.listing = [_f('IMG_1.jpg', 50), _f('IMG_2.jpg', 60)];
        api.stoppedEntries = [
          for (final f in files)
            SourceEntryDto(
              relPath: f.relPath,
              size: f.size,
              modifiedMs: f.modifiedMs,
              docUri: f.docUri,
            ),
        ];
        api.resumePlan = _plan(files);
        await c.resume();
        expect(c.state, ChartImportState.stopped);
        expect(c.stopWhy, 'That is a different folder. Pick Maps to resume.');
        expect(
          api.importCalls.where((e) => e.startsWith('importResumePlan')),
          isEmpty,
        );
        expect(
          platform.calls.where((e) => e.startsWith('startImport')),
          isEmpty,
        );
        // The stopped import stays, and the wrong folder's permission goes.
        await pumpEventQueue();
        expect(
          platform.calls.where((e) => e.startsWith('releaseGrants')),
          isNotEmpty,
        );
      },
    );

    test(
      'a re-picked folder with another address but the same files resumes',
      () async {
        platform.listError = const ChartImportPlatformError(
          'list_failed',
          'Maps: Permission Denial',
        );
        platform.listErrorOnce = true;
        platform.tree = const PickedTree(
          uri: 'content://other.provider/maps',
          name: 'Maps',
        );
        // One of the two files is gone from the folder: still the same one.
        platform.listing = [files.first];
        api.stoppedEntries = [
          for (final f in files)
            SourceEntryDto(
              relPath: f.relPath,
              size: f.size,
              modifiedMs: f.modifiedMs,
              docUri: f.docUri,
            ),
        ];
        api.resumePlan = _plan(files);
        await c.resume();
        expect(c.state, ChartImportState.copying);
      },
    );

    test('resume with the picker backed out stays stopped', () async {
      platform.listError = const ChartImportPlatformError(
        'list_failed',
        'Maps: Permission Denial',
      );
      platform.tree = null;
      await c.resume();
      expect(c.state, ChartImportState.stopped);
      expect(api.importCalls, isEmpty);
    });

    test('resumeShortOfSpaceGoesToCheck', () async {
      api.resumePlan = _plan(files, fits: false, free: 10);
      await c.resume();
      expect(c.state, ChartImportState.checking);
      expect(c.plan!.fits, isFalse);
      expect(api.importCalls, ['importResumePlan imp1']);
      expect(platform.calls.where((e) => e.startsWith('startImport')), isEmpty);
      // Backing out forgets the plan and leaves the import stopped.
      await c.discard();
      expect(c.state, ChartImportState.stopped);
      expect(api.importCalls.last, 'importAbort');
      expect(
        api.importCalls.where((e) => e.startsWith('importDiscard')),
        isEmpty,
      );
    });

    test('a resume the engine cannot plan goes back to stopped', () async {
      api.resumeError = const BridgeError(
        kind: BridgeErrorKind.notFound,
        message: 'The import is gone.',
      );
      await c.resume();
      expect(c.state, ChartImportState.stopped);
      expect(c.stopWhy, 'The import is gone.');
      expect(api.importCalls, ['importResumePlan imp1']);
    });

    test(
      'a resumed import that cannot start is stopped again, not lost',
      () async {
        api.resumePlan = _plan(files);
        api.startError = const BridgeError(
          kind: BridgeErrorKind.importBusy,
          message: 'Another import is running.',
        );
        await c.resume();
        expect(c.state, ChartImportState.stopped);
        expect(c.stopWhy, 'Another import is running.');
        expect(api.importCalls, contains('importAbort'));
        expect(api.importCalls, isNot(contains('importCancel')));
        expect(
          api.importCalls.where((e) => e.startsWith('importDiscard')),
          isEmpty,
        );
      },
    );

    test('a resumed import that stops again can resume again', () async {
      api.resumePlan = _plan(files);
      await c.resume();
      api.emitImportEnded('imp1', why: 'a.kap: read failed');
      await pumpEventQueue();
      expect(c.state, ChartImportState.stopped);
      expect(c.stopWhy, 'a.kap: read failed');
    });

    test('discardStoppedFreesAndReleasesGrants', () async {
      await c.discardStopped();
      expect(api.importCalls, ['importDiscard imp1']);
      expect(platform.calls, ['releaseGrants']);
      expect(c.state, ChartImportState.idle);
      // The slot is free: a new import may be prepared.
      expect(await c.prepare(const ImportFolder()), ChartImportPrepare.ready);
    });

    test('a discard that fails keeps the stopped import', () async {
      api.discardError = const BridgeError(
        kind: BridgeErrorKind.importBusy,
        message: 'Another import is running.',
      );
      await c.discardStopped();
      expect(c.state, ChartImportState.stopped);
      expect(c.stopWhy, 'Another import is running.');
      expect(platform.calls, isEmpty, reason: 'permission kept');
    });
  });

  test('second_import_refused_while_one_runs', () async {
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(await c.prepare(const ImportFiles()), ChartImportPrepare.busy);
    expect(c.state, ChartImportState.copying);
  });

  test('a second prepare is refused while one waits in the check', () async {
    await c.prepare(const ImportFolder());
    expect(await c.prepare(const ImportFiles()), ChartImportPrepare.busy);
  });

  test('discard throws the plan away', () async {
    await c.prepare(const ImportFolder());
    await c.discard();
    expect(c.state, ChartImportState.idle);
    expect(
      api.importCalls.where((e) => e != 'importState').last,
      'importAbort',
    );
  });

  test('begin is refused when the plan does not fit', () async {
    api.nextPlan = _plan(files, fits: false, free: 10);
    await c.prepare(const ImportFolder());
    await c.begin();
    expect(c.state, ChartImportState.checking);
    expect(api.importCalls, isNot(contains('importStart imp1')));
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
    expect(api.importCalls.first, 'importUpdatePlan /data/Charts Maps');
  });

  test('single files go to the files plan', () async {
    platform.files = [_f('x.kap', 5)];
    await c.prepare(const ImportFiles());
    expect(api.importCalls.first, 'importFilesPlan /data/Charts');
    expect(c.sourceName, isNull);
  });

  group('time left', () {
    test('time_left_from_recent_rate', () async {
      await c.prepare(const ImportFolder());
      await c.begin();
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
      api.emitImportEnded('imp1', done: true);
      await pumpEventQueue();
      expect(c.timeLeft, isNull);
    });

    test('progress of another import is ignored', () async {
      await c.prepare(const ImportFolder());
      await c.begin();
      api.emitImportProgress('other', 300, 400);
      await pumpEventQueue();
      expect(c.bytesDone, 0);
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

  group('what the import gave', () {
    const report = ImportReportDto(
      charts: 1,
      unreadable: 2,
      firstUnreadable: 'broken.kap',
      cancelled: 3,
    );

    Future<void> running() async {
      await c.prepare(const ImportFolder());
      await c.begin();
    }

    void expectReport() {
      final r = c.result!;
      expect(c.state, ChartImportState.done);
      expect(
        (r.charts, r.unreadable, r.firstUnreadable, r.cancelled),
        (1, 2, 'broken.kap', 3),
      );
      expect(r.files, 2);
      expect(api.importCalls, contains('importReport imp1'));
    }

    for (final engineFirst in [true, false]) {
      final first = engineFirst ? 'engine' : 'service';
      test('is read when the $first says it ended first', () async {
        api.report = report;
        await running();
        void engine() => api.emitImportEnded('imp1', done: true);
        void service() => platform.emitEnded('imp1', 'done');
        engineFirst ? engine() : service();
        await pumpEventQueue();
        expectReport();
        engineFirst ? service() : engine();
        await pumpEventQueue();
        expectReport();
      });
    }

    test('is left out when the engine has none', () async {
      await running();
      api.emitImportEnded('imp1', done: true);
      await pumpEventQueue();
      expect(c.state, ChartImportState.done);
      expect((c.result!.charts, c.result!.files), (null, 2));
    });

    test('is left out when reading it fails', () async {
      api.reportError = StateError('no');
      await running();
      api.emitImportEnded('imp1', done: true);
      await pumpEventQueue();
      expect(c.state, ChartImportState.done);
      expect((c.result!.charts, c.result!.unreadable), (null, 0));
    });
  });
}
