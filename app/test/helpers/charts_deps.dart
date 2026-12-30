// SPDX-License-Identifier: GPL-3.0-or-later

// What the folder page and Problem files need to be pumped alone.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/settings_deps.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

class ChartsFixture {
  final api = FakeEngineApi();
  final platform = FakeSettingsPlatform();
  final importPlatform = FakeChartImportPlatform();
  late final controller = ChartImportController(
    api: api,
    platform: importPlatform,
  );
  late final watch = AnchorWatch(
    api: api,
    hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
  )..start();
  final shownAreas = <PackBoxDto>[];
  final shownFolders = <String>[];

  SettingsDeps deps({
    bool android = false,
    bool show = true,
    FakeEngineApi? engine,
  }) {
    platform.isAndroid = android;
    return SettingsDeps(
      api: engine ?? api,
      watch: watch,
      mode: ValueNotifier(ColourModeDto.day),
      size: ValueNotifier(UiSize.auto),
      onSizeChanged: (_) {},
      bearings: ValueNotifier(BearingMode.trueOnly),
      onBearingsChanged: (_) {},
      mapCentre: () => const LatLng(10, 70),
      platform: platform,
      tidePrefs: TidePrefsController(),
      chartImport: android ? controller : null,
      onShowFolder: show
          ? (area, folder) {
              shownAreas.add(area);
              shownFolders.add(folder);
            }
          : null,
    );
  }

  Future<void> close() async {
    watch.dispose();
    controller.dispose();
    await api.close();
  }
}

void chartsChanged(FakeEngineApi api) =>
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));

/// Pumps [page] pushed over a plain home, so it can close itself.
Future<void> pumpPushed(
  WidgetTester tester,
  Widget page, {
  UiDensity density = UiDensity.comfortable,
  ColourModeDto mode = ColourModeDto.day,
  Size view = const Size(360, 640),
  double textScale = 1,
}) async {
  tester.view.physicalSize = view;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final nav = GlobalKey<NavigatorState>();
  await tester.pumpWidget(
    MaterialApp(
      navigatorKey: nav,
      theme: DhruvaTheme.of(mode, density: density),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context)
            .copyWith(textScaler: TextScaler.linear(textScale)),
        child: child!,
      ),
      home: const Scaffold(body: Text('home')),
    ),
  );
  nav.currentState!.push(MaterialPageRoute<void>(builder: (_) => page));
  await tester.pumpAndSettle();
}

ChartInfoDto aChart(
  String path, {
  int scale = 12000,
  ChartKindDto kind = ChartKindDto.enc,
  int adjusted = 0,
  double west = 10,
}) => ChartInfoDto(
  path: path,
  name: path.split('/').last,
  kind: kind,
  south: 1,
  west: west,
  north: 2,
  east: west + 1,
  scale: scale,
  adjustedAreas: adjusted,
);
