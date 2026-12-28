// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:dhruva/settings/library_dirs_watcher.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late FakeEngineApi api;
  late FakeChartImportPlatform platform;
  late LibraryDirsWatcher watcher;

  setUp(() {
    api = FakeEngineApi();
    platform = FakeChartImportPlatform();
    watcher = LibraryDirsWatcher(api: api, platform: platform);
  });
  tearDown(() async {
    watcher.dispose();
    await api.close();
  });

  test('a_volume_event_gives_the_engine_the_folders_and_a_rescan', () async {
    platform.dirs = ['/data/Charts', '/sd/Charts'];
    platform.fireVolumeChange();
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, [
      ['/data/Charts', '/sd/Charts'],
    ]);
    expect(api.setLibraryDirsRescans, [true]);
  });

  test('an_error_from_the_platform_sends_nothing', () async {
    platform.libraryDirsError = const ChartImportPlatformError('io', 'gone');
    platform.fireVolumeChange();
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, isEmpty);
    // Later events still work.
    platform.libraryDirsError = null;
    platform.fireVolumeChange();
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, hasLength(1));
  });

  test('an_empty_list_is_never_sent', () async {
    platform.dirs = [];
    platform.fireVolumeChange();
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, isEmpty);
  });

  test('an_event_while_one_runs_runs_once_more_after', () async {
    final gate = Completer<void>();
    platform.dirs = ['/a'];
    platform.onLibraryDirs = () => gate.future;
    platform.fireVolumeChange();
    await pumpEventQueue();
    platform.dirs = ['/a', '/b'];
    platform.fireVolumeChange();
    platform.fireVolumeChange();
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, isEmpty);
    platform.onLibraryDirs = null;
    gate.complete();
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, [
      ['/a'],
      ['/a', '/b'],
    ]);
  });

  test('resuming_the_app_refreshes_too', () async {
    platform.dirs = ['/data/Charts'];
    watcher.didChangeAppLifecycleState(AppLifecycleState.paused);
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, isEmpty);
    watcher.didChangeAppLifecycleState(AppLifecycleState.resumed);
    await pumpEventQueue();
    expect(api.setLibraryDirsCalls, hasLength(1));
  });

  test('resuming_the_app_tells_the_chart_import', () async {
    var resumed = 0;
    final w = LibraryDirsWatcher(
      api: api,
      platform: platform,
      onResume: () => resumed++,
    );
    addTearDown(w.dispose);
    w.didChangeAppLifecycleState(AppLifecycleState.paused);
    expect(resumed, 0);
    w.didChangeAppLifecycleState(AppLifecycleState.resumed);
    expect(resumed, 1);
  });
}
