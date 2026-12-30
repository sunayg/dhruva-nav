// SPDX-License-Identifier: GPL-3.0-or-later

/// Plugins played in Dart, for prototypes of plugin panels. A [SimPlugin]
/// does what a WebAssembly plugin would: it answers its panel as a tree of
/// nodes and takes the person's actions. The app shows the tree with its
/// real plugin panel code, so the panel looks exactly as a plugin's would.
library;

import 'dart:async';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64Util;

import 'package:dhruva_fakes/fake_engine_api.dart';

/// The fake engine, with plugins played by [SimPlugin]s.
class PluginApi extends FakeEngineApi {
  final _sims = <String, SimPlugin>{};
  int _offer = 100;

  /// Installs and starts [sim], and lists its panel in the Menu.
  Future<void> addSim(SimPlugin sim) async {
    _sims[sim.id] = sim;
    sim._api = this;
    nextOffer = InstallOfferDto(
      token: PlatformInt64Util.from(_offer++),
      manifest: PluginManifestDto(
        id: sim.id,
        name: sim.name,
        icon: sim.icon,
        version: '0.1.0',
        api: '0.1.0',
        author: 'Prototype',
        licence: 'GPL-3.0-or-later',
        description: sim.name,
        permissions: [
          for (final p in sim.permissions)
            PluginPermissionDto(permission: p, reason: '', granted: true),
        ],
        hosts: sim.hosts,
        memoryBytes: PlatformInt64Util.from(64 << 20),
        storageBytes: PlatformInt64Util.from(256 << 20),
      ),
      signed: false,
      trust: TrustDto.newPlugin,
      newPermissions: sim.permissions,
      newHosts: sim.hosts,
      positionAndNetwork: true,
    );
    pluginPanelList = [
      ...pluginPanelList,
      PluginPanelInfoDto(
        menu: true,
        plugin: sim.id,
        panel: sim.panel,
        title: sim.title,
      ),
    ];
    final o = await pluginInspect(Uint8List(1));
    await pluginInstall(o.token, turnOn: true);
    // The app may start listening only after this (a use case adds the
    // plugin before the app is built): say it again once it runs.
    _later = Timer(const Duration(milliseconds: 800), () {
      emitPluginEvent(
        PluginEventDto(
          kind: PluginEventKind.stateChanged,
          plugin: sim.id,
          extensions: const [],
          names: const [],
        ),
      );
    });
  }

  Timer? _later;

  @override
  UiNodeDto? pluginPanel(String id, String panel) {
    final s = _sims[id];
    if (s != null && s.panel == panel) return s.build();
    return super.pluginPanel(id, panel);
  }

  @override
  Future<void> pluginUi(
    String id,
    String panel,
    String node,
    UiActionDto a,
  ) async {
    await super.pluginUi(id, panel, node, a);
    _sims[id]?.act(node, a);
  }

  @override
  void pluginCancelJob(String id, int job) {
    super.pluginCancelJob(id, job);
    _sims[id]?.cancel(job);
  }

  /// A draft the plugin proposes: the app's drafts strip shows it.
  void propose(DraftDto d) {
    draftList = [...draftList, d];
    emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.draftsChanged,
        extensions: [],
        names: [],
      ),
    );
  }

  void disposeSims() {
    _later?.cancel();
    for (final s in _sims.values) {
      s.dispose();
    }
  }
}

/// A plugin played in Dart: one panel.
abstract class SimPlugin {
  String get id;
  String get name;

  /// The icon name its manifest would give.
  String? get icon => null;
  String get panel => 'main';
  String get title => '';
  List<PermissionDto> get permissions => const [PermissionDto.network];
  List<String> get hosts => const [];

  PluginApi? _api;
  PluginApi get api => _api!;

  /// The panel as it is now.
  UiNodeDto build();

  /// The person acted on [node].
  void act(String node, UiActionDto a);

  /// The person pressed Cancel on the progress of [job].
  void cancel(int job) {}

  /// Tell the app the panel changed (it reads [build] again).
  void changed() => _api?.emitPluginEvent(
    PluginEventDto(
      kind: PluginEventKind.panelChanged,
      plugin: id,
      panel: panel,
      extensions: const [],
      names: const [],
    ),
  );

  final _timers = <Timer>[];

  /// A timer the world cancels when it goes.
  Timer every(Duration d, void Function(Timer t) f) {
    final t = Timer.periodic(d, f);
    _timers.add(t);
    return t;
  }

  /// Stops every timer (the world goes, or the plugin starts again).
  void dispose() {
    for (final t in _timers) {
      t.cancel();
    }
    _timers.clear();
  }
}

// ---- building a panel tree ----

UiNodeDto _n(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  TextStyleDto? style,
  QuantityDto? quantity,
  double? number,
  double? min,
  double? max,
  double? step,
  bool? slider,
  List<UiFactDto> facts = const [],
  List<String> columns = const [],
  List<List<String>> rows = const [],
  int? job,
  double? fraction,
  PluginLevelDto? level,
  bool? on,
  List<String> options = const [],
  int? selected,
  int? utcMs,
  LatLonDto? at,
  ButtonStyleDto? buttonStyle,
  GeoBoxDto? area,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  textStyle: style,
  quantity: quantity,
  number: number,
  min: min,
  max: max,
  step: step,
  slider: slider,
  facts: facts,
  columns: columns,
  rows: rows,
  job: job == null ? null : PlatformInt64Util.from(job),
  fraction: fraction,
  level: level,
  on_: on,
  options: options,
  selected: selected,
  utcMs: utcMs == null ? null : PlatformInt64Util.from(utcMs),
  at: at,
  buttonStyle: buttonStyle,
  area: area,
  cells: const [],
  hints: const [],
  pickRows: const [],
);

UiNodeDto column(List<UiNodeDto?> c) =>
    _n('root', UiKindDto.column, children: c.nonNulls.toList());
UiNodeDto section(String id, String title, List<UiNodeDto?> c) =>
    _n(id, UiKindDto.section, label: title, children: c.nonNulls.toList());
UiNodeDto row(String id, List<UiNodeDto?> c) =>
    _n(id, UiKindDto.row, children: c.nonNulls.toList());
UiNodeDto text(String id, String t, [TextStyleDto s = TextStyleDto.body]) =>
    _n(id, UiKindDto.text, text: t, style: s);
UiNodeDto caption(String id, String t) => text(id, t, TextStyleDto.caption);
UiNodeDto heading(String id, String t) => text(id, t, TextStyleDto.heading);
UiNodeDto status(String id, String t, {bool warn = false}) => _n(
  id,
  UiKindDto.status,
  text: t,
  level: warn ? PluginLevelDto.warning : PluginLevelDto.info,
);
UiNodeDto button(
  String id,
  String label, [
  ButtonStyleDto s = ButtonStyleDto.normal,
]) => _n(id, UiKindDto.button, label: label, buttonStyle: s);
UiNodeDto toggle(String id, String label, bool on) =>
    _n(id, UiKindDto.toggle, label: label, on: on);
UiNodeDto choice(String id, String label, List<String> o, int sel) =>
    _n(id, UiKindDto.choice, label: label, options: o, selected: sel);
UiNodeDto slider(
  String id,
  String label,
  double v,
  double min,
  double max, [
  QuantityDto? q,
]) => _n(
  id,
  UiKindDto.number,
  label: label,
  number: v,
  min: min,
  max: max,
  step: 1,
  slider: true,
  quantity: q,
);
UiNodeDto progress(String id, String t, double? f, int job) =>
    _n(id, UiKindDto.progress, text: t, fraction: f, job: job);
UiNodeDto areaField(String id, String label, GeoBoxDto? a) =>
    _n(id, UiKindDto.area, label: label, area: a);
UiNodeDto positionField(String id, String label, LatLonDto? at) =>
    _n(id, UiKindDto.position, label: label, at: at);
UiNodeDto fileField(String id, String label, String? name) =>
    _n(id, UiKindDto.file, label: label, text: name);
UiNodeDto dateTimeField(String id, String label, int utcMs) =>
    _n(id, UiKindDto.dateTime, label: label, utcMs: utcMs);
UiNodeDto facts(String id, List<(String, String)> f) => _n(
  id,
  UiKindDto.facts,
  facts: [for (final (l, v) in f) UiFactDto(label: l, value: v)],
);
UiNodeDto table(String id, List<String> cols, List<List<String>> r) =>
    _n(id, UiKindDto.table, columns: cols, rows: r);
UiNodeDto divider(String id) => _n(id, UiKindDto.divider);
