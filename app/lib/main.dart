// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show ExternalLibrary;
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import 'anchor/alarm_service.dart' show AndroidAlarmService;
import 'app.dart';
import 'engine/engine_api.dart';
import 'gps/device_gps.dart';
import 'licences.dart';
import 'downloads/download_service.dart';
import 'downloads/downloads_controller.dart';
import 'downloads/network_state.dart';
import 'gpx/gpx_actions.dart';
import 'settings/chart_import_controller.dart';
import 'settings/chart_import_platform.dart';
import 'settings/chart_view.dart';
import 'settings/colour_mode_store.dart';
import 'settings/library_dirs_watcher.dart';
import 'settings/ui_prefs.dart';
import 'src/rust/frb_generated.dart';
import 'theme.dart';
import 'tides/tide_prefs.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  registerLicences();
  runApp(const BootApp());
}

/// End-to-end tests only (`integration_test/e2e_test.dart`, issue #109):
/// a chart source list (JSON) that replaces the built-in one, with
/// downloads allowed from `http://127.0.0.1`, where the test serves a small
/// pack. Set before [main]; the app itself never sets it.
@visibleForTesting
String? e2eChartSources;

/// End-to-end tests only: hold the first chart scan this many seconds, as
/// a large chart set's scan takes on a phone (#102). Used only with
/// [e2eChartSources].
@visibleForTesting
int e2eFirstScanHoldS = 0;

/// The engine, opened once per process. Each [BootApp] uses the same one:
/// the end-to-end tests start the app again for every flow, and the engine
/// can be opened only once.
final Future<_Started> _started = _openEngine();

/// Developer switch: `DHRUVA_SIM` in the environment (Linux) or
/// `--dart-define=DHRUVA_SIM=...` (any platform) starts the simulator at
/// launch, 6 kn heading 250°. `1` starts at the chart's centre (the last
/// viewed place, else the world view's centre); `lat,lon` starts there.
/// The settings screen has the everyday simulator controls.
String? get _simSwitch {
  const defined = String.fromEnvironment('DHRUVA_SIM');
  return defined.isNotEmpty ? defined : Platform.environment['DHRUVA_SIM'];
}

/// Chart folders used until the user saves their own: `DHRUVA_CHART_DIRS`
/// (colon-separated), else `~/Documents/Charts` on Linux if it exists.
List<String> _defaultChartDirs() {
  final env = Platform.environment['DHRUVA_CHART_DIRS'];
  if (env != null && env.isNotEmpty) {
    return env.split(':').where((d) => d.isNotEmpty).toList();
  }
  final home = Platform.environment['HOME'];
  if (Platform.isLinux && home != null) {
    final dir = Directory('$home/Documents/Charts');
    if (dir.existsSync()) return [dir.path];
  }
  return const [];
}

/// On Linux the build puts `libdhruva_bridge.so` in the bundle's `lib/`
/// next to the executable (see linux/CMakeLists.txt). On Android it is in
/// the APK's jniLibs and the default loader finds it by name.
ExternalLibrary? _nativeLibrary() {
  if (!Platform.isLinux) return null;
  final exeDir = File(Platform.resolvedExecutable).parent.path;
  final so = File('$exeDir/lib/libdhruva_bridge.so');
  return so.existsSync() ? ExternalLibrary.open(so.path) : null;
}

/// What the app needs once the engine is open.
typedef _Started = ({
  EngineApi api,
  DeviceGps gps,
  ColourModeDto mode,
  ColourModeStore modeStore,
  ({
    UiSize size,
    bool instrumentsFolded,
    bool sidebarFolded,
    BearingMode bearings,
    ChartView? lastView,
    bool holdHintSeen,
  })
  ui,
  UiPrefsStore uiStore,
  TidePrefsController tidePrefs,
  Stream<OpenedFile> openedGpx,
  ChartImportController chartImport,
  LibraryDirsWatcher? libraryWatcher,
  DownloadsController downloads,
  NetworkState network,
});

Future<_Started> _openEngine() async {
  await RustLib.init(externalLibrary: _nativeLibrary());
  final dataDir = (await getApplicationSupportDirectory()).path;
  // Android reads charts only from its own Charts folders: a saved folder
  // outside them may look empty, and the scan says so.
  final storageLimited = Platform.isAndroid;
  // Android: the app's own Charts folders, where imports go.
  final importPlatform = DefaultChartImportPlatform();
  var libraryDirs = const <String>[];
  if (Platform.isAndroid) {
    try {
      libraryDirs = await importPlatform.libraryDirs();
    } catch (e) {
      debugPrint('Dhruva: no Charts folders: $e');
    }
  } else if (Platform.isLinux) {
    // Downloads go to <dataDir>/Charts.
    libraryDirs = linuxLibraryDirs(dataDir);
  }
  final api = await BridgeEngineApi.open(
    dataDir: dataDir,
    chartDirs: _defaultChartDirs(),
    storageLimited: storageLimited,
    libraryDirs: libraryDirs,
    e2eChartSources: e2eChartSources,
    e2eFirstScanHoldS: e2eFirstScanHoldS,
  );
  // The chart folders are scanned in the background after open; the
  // charts arrive with a ChartsChanged event (the chart screen redraws
  // its tiles then).
  debugPrint('Dhruva: engine open; scanning chart folders');
  final ui = await FileUiPrefsStore.load(Directory(dataDir));
  final simAt = simStartFromSwitch(_simSwitch, ui.lastView);
  if (simAt != null) {
    api.setSimulator(
      SimConfigDto(
        start: LatLonDto(lat: simAt.lat, lon: simAt.lon),
        sogKn: 6,
        cogDeg: 250,
      ),
    );
  }
  // Copies of GPX files left in the cache by a crash or a kill go first,
  // in the background; a file opened from outside is looked for after that.
  final opened = OpenedGpx();
  opened.start(
    getTemporaryDirectory().then(clearGpxCache).catchError((Object e) {
      debugPrint('Dhruva: GPX cache not cleared: $e');
    }),
  );
  final gps = DeviceGps(api);
  unawaited(gps.start());
  // Read before the first frame, so a launch at night never flashes Day.
  final modeFile = File('$dataDir/colour_mode');
  final mode = await FileColourModeStore.load(modeFile) ?? ColourModeDto.day;
  final tidePrefs = TidePrefsController(
    initial: await FileTidePrefsStore.load(Directory(dataDir)),
    store: FileTidePrefsStore(Directory(dataDir)),
  );
  // Android: the download service and the system's metered flag. Linux:
  // no service; NetworkManager's flag when it can say.
  final channel = Platform.isAndroid ? DownloadChannel() : null;
  final network = channel != null
      ? AndroidNetworkState(channel)
      : Platform.isLinux
      ? LinuxNetworkState()
      : const DefaultNetworkState();
  final downloads = DownloadsController(api: api);
  // Lives as long as the app; it listens to the controller.
  DownloadService(
    controller: downloads,
    api: api,
    channel: channel,
    // Android 13+: ask for notifications at the first download (the app's
    // own request path). A refusal does not stop the download.
    askNotifications: channel == null
        ? null
        : AndroidAlarmService().requestNotificationPermission,
  );
  NetworkEngineLink(network: network, api: api).start();
  final chartImport = ChartImportController(
    api: api,
    platform: importPlatform,
    // Android 13+: the progress notification needs it. A refusal does not
    // stop the import.
    askNotifications: Platform.isAndroid
        ? AndroidAlarmService().requestNotificationPermission
        : null,
  );
  // Android only: an import may have run on, or stopped, while the app was
  // gone. Later it is read again each time the app comes back.
  if (Platform.isAndroid) unawaited(chartImport.load());
  return (
    api: api,
    gps: gps,
    mode: mode,
    modeStore: FileColourModeStore(modeFile),
    ui: ui,
    uiStore: FileUiPrefsStore(Directory(dataDir)),
    tidePrefs: tidePrefs,
    openedGpx: opened.files,
    chartImport: chartImport,
    // An SD card put in or taken out while the app runs (#168). Also the
    // app's one resume hook: the chart import reads its state again.
    libraryWatcher: Platform.isAndroid
        // Once now too: a card put in or taken out since the folders were
        // read above is seen without waiting for the next event.
        ? (LibraryDirsWatcher(
            api: api,
            platform: importPlatform,
            onResume: () => unawaited(chartImport.load()),
          )..refresh())
        : null,
    downloads: downloads,
    network: network,
  );
}

/// Opens the engine behind a dark screen, then shows the chart. Opening
/// is quick: charts are scanned afterwards, in the background.
class BootApp extends StatefulWidget {
  const BootApp({super.key});

  @override
  State<BootApp> createState() => _BootAppState();
}

class _BootAppState extends State<BootApp> {
  final Future<_Started> _engine = _started;

  @override
  void dispose() {
    _engine.then((s) => s.libraryWatcher?.dispose(), onError: (_) {});
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => FutureBuilder<_Started>(
    future: _engine,
    builder: (context, snap) {
      if (snap.data case final started?) {
        return DhruvaApp(
          api: started.api,
          gpsOff: started.gps.off,
          deviceGps: started.gps,
          initialMode: started.mode,
          modeStore: started.modeStore,
          initialSize: started.ui.size,
          initialInstrumentsFolded: started.ui.instrumentsFolded,
          initialSidebarFolded: started.ui.sidebarFolded,
          initialBearings: started.ui.bearings,
          initialChartView: started.ui.lastView,
          initialHoldHintSeen: started.ui.holdHintSeen,
          uiPrefsStore: started.uiStore,
          tidePrefs: started.tidePrefs,
          openedGpx: started.openedGpx,
          chartImport: started.chartImport,
          downloads: started.downloads,
          networkState: started.network,
        );
      }
      return MaterialApp(
        debugShowCheckedModeBanner: false,
        // Dark while starting: the app may be opened at night.
        theme: DhruvaTheme.of(ColourModeDto.night),
        home: Scaffold(
          body: Center(
            child: Padding(
              padding: const EdgeInsets.all(24),
              child: snap.hasError
                  ? SelectableText(
                      'Could not start the chart engine:\n${snap.error}',
                      style: const TextStyle(fontSize: 20),
                    )
                  : const Text(
                      'Opening charts…',
                      style: TextStyle(fontSize: 24),
                    ),
            ),
          ),
        ),
      );
    },
  );
}
