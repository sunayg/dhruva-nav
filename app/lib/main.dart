// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show ExternalLibrary;
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import 'app.dart';
import 'engine/engine_api.dart';
import 'gps/device_gps.dart';
import 'src/rust/frb_generated.dart';
import 'theme.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const BootApp());
}

/// Developer switch: `DHRUVA_SIM=1` in the environment (Linux) or
/// `--dart-define=DHRUVA_SIM=1` (any platform) starts the simulator at
/// launch: 6 kn heading 250° off Mumbai. The settings screen has the
/// everyday simulator controls.
bool get _simRequested =>
    const bool.fromEnvironment('DHRUVA_SIM') ||
    Platform.environment['DHRUVA_SIM'] == '1';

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

Future<EngineApi> _openEngine() async {
  await RustLib.init(externalLibrary: _nativeLibrary());
  final dataDir = (await getApplicationSupportDirectory()).path;
  final api = await BridgeEngineApi.open(
    dataDir: dataDir,
    chartDirs: _defaultChartDirs(),
  );
  debugPrint(
    'Dhruva: engine open; ${api.charts().length} charts, '
    '${api.chartErrors().length} chart errors',
  );
  if (_simRequested) {
    api.setSimulator(
      const SimConfigDto(
        start: LatLonDto(lat: 18.92, lon: 72.83),
        sogKn: 6,
        cogDeg: 250,
      ),
    );
  }
  unawaited(DeviceGps(api).start());
  return api;
}

/// Opens the engine (which can take a few seconds while charts are
/// scanned) behind a dark screen, then shows the chart.
class BootApp extends StatefulWidget {
  const BootApp({super.key});

  @override
  State<BootApp> createState() => _BootAppState();
}

class _BootAppState extends State<BootApp> {
  final Future<EngineApi> _engine = _openEngine();

  @override
  Widget build(BuildContext context) => FutureBuilder<EngineApi>(
    future: _engine,
    builder: (context, snap) {
      final api = snap.data;
      if (api != null) return DhruvaApp(api: api);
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
