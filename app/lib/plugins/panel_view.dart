// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's panel: the tree the engine holds, shown with Dhruva's own
/// widgets. The tree is flattened (columns and sections vanish) into a list
/// built lazily, so a big panel costs only what is on screen. Opens beside
/// the chart when the screen is wide enough, else as a bottom sheet, as the
/// tide panel does. The panel always shows the plugin's name.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../mob/mob_scope.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import 'off_frame.dart';
import 'panel_rows.dart';
import 'panel_units.dart';
import 'panel_widgets.dart';
import 'place_pick.dart' show PickPlace;
import 'plugin_widgets.dart' show stateWords;
import 'plugins_screen.dart';
import 'view_area.dart';

/// Counts the node widgets built, so a test can show a big panel is lazy.
abstract final class PanelStats {
  @visibleForTesting
  static int built = 0;
}

/// Whether a panel opens beside the chart, given the width of the chart
/// page (the screen less any strips column beside it): when there is room
/// for two panels, so the chart always keeps at least a panel's width.
/// Else it is a bottom sheet.
bool panelBesideChart(BuildContext context, double pageWidth) =>
    pageWidth >= 2 * DhruvaSizes.of(context).panelWidth;

class PluginPanelView extends StatefulWidget {
  const PluginPanelView({
    super.key,
    required this.api,
    required this.plugin,
    required this.pluginName,
    required this.panel,
    this.title,
    this.bearings = BearingMode.trueOnly,
    this.onClose,
    this.mobInHeader = false,
    this.pickPlace,
    this.pickArea,
    this.viewArea,
    this.units = const PanelUnits(),
    this.live,
    this.hideButton = false,
    this.onHidden,
  });

  final EngineApi api;
  final String plugin;

  /// Ages and field values in the panel's rows and tables.
  final LiveValues? live;

  /// Ends the panel with `Hide <plugin name>`: for one opened from a chart
  /// button. [onHidden] closes it.
  final bool hideButton;
  final VoidCallback? onHidden;

  /// The chart picks the area of this panel; see [ViewAreaController].
  final ViewAreaController? viewArea;

  /// The plugin's name, always shown in the header.
  final String pluginName;
  final String panel;

  /// The panel's own title, when it adds to the plugin's name.
  final String? title;
  final BearingMode bearings;
  final VoidCallback? onClose;

  /// Only for the bottom sheet (the side panel sits beside the chart's own
  /// MOB button).
  final bool mobInHeader;

  /// Picks a place on the chart, for a position field.
  final PickPlace? pickPlace;

  /// Draws a box on the chart, for an area field (none: only typing).
  final Future<GeoBoxDto?> Function(GeoBoxDto? initial)? pickArea;

  /// The user's height unit and time zone.
  final PanelUnits units;

  @override
  State<PluginPanelView> createState() => _PluginPanelViewState();
}

class _PluginPanelViewState extends State<PluginPanelView> {
  StreamSubscription<EngineEventDto>? _sub;
  UiNodeDto? _tree;
  List<PanelItem> _items = const [];
  String? _error;

  /// Why there is no panel: the engine stopped the plugin.
  PluginStoppedDto? _stopped;

  @override
  void initState() {
    super.initState();
    _sub = widget.api.events().listen(_onEvent);
    widget.live?.addListener(_liveChanged);
    _read();
  }

  void _liveChanged() {
    if (mounted) setState(() {});
  }

  @override
  void didUpdateWidget(PluginPanelView old) {
    super.didUpdateWidget(old);
    if (old.live != widget.live) {
      old.live?.removeListener(_liveChanged);
      widget.live?.addListener(_liveChanged);
    }
    if (old.plugin != widget.plugin ||
        old.panel != widget.panel ||
        !identical(old.api, widget.api)) {
      _read();
    }
  }

  @override
  void dispose() {
    _sub?.cancel();
    widget.live?.removeListener(_liveChanged);
    super.dispose();
  }

  void _onEvent(EngineEventDto e) {
    if (e.kind != EngineEventKind.plugins || !mounted) return;
    final p = e.plugin;
    if (p == null || p.plugin != widget.plugin) return;
    if ((p.kind == PluginEventKind.panelChanged && p.panel == widget.panel) ||
        p.kind == PluginEventKind.stateChanged) {
      setState(_read);
    }
  }

  void _read() {
    try {
      _tree = widget.api.pluginPanel(widget.plugin, widget.panel);
    } catch (e) {
      debugPrint('Could not read the panel: $e');
      _tree = null;
    }
    _stopped = _readStopped();
    if (_stopped != null) {
      _tree = null;
      _error = null;
    }
    final t = _tree;
    _items = t == null ? const [] : flattenPanel(t);
    if (widget.viewArea case final view?) {
      // It may move the chart: not while this frame is built.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) view.tree(t);
      });
    }
  }

  PluginStoppedDto? _readStopped() {
    try {
      return widget.api
          .pluginPanels()
          .where((p) => p.plugin == widget.plugin && p.panel == widget.panel)
          .firstOrNull
          ?.stopped;
    } catch (e) {
      debugPrint('Could not read the panels: $e');
      return null;
    }
  }

  Future<void> _act(String node, UiActionDto a) async {
    try {
      if (widget.viewArea case final view?) {
        // The box framed now goes first.
        await view.flush();
        view.acted();
      }
      await widget.api.pluginUi(widget.plugin, widget.panel, node, a);
      if (mounted && _error != null) setState(() => _error = null);
    } on BridgeError catch (e) {
      if (!mounted) return;
      // The plugin may have stopped since the panel was drawn: then that is
      // what to say.
      setState(() {
        _read();
        if (_stopped == null) _error = e.message;
      });
    }
  }

  double? _magnetic(double trueDeg) {
    try {
      final fix = widget.api.lastFix();
      if (fix == null) return null;
      return widget.api.magneticBearing(fix.pos.lat, fix.pos.lon, trueDeg);
    } catch (_) {
      return null;
    }
  }

  /// The plugin's one switch, off. Charts has it to turn on again.
  Widget _hide(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.gap),
      child: Align(
        alignment: Alignment.centerLeft,
        child: TextButton(
          key: const Key('pluginPanelHide'),
          style: TextButton.styleFrom(
            minimumSize: Size(sizes.buttonMinWidth, sizes.button),
          ),
          onPressed: () async {
            try {
              await widget.api.setPluginShown(widget.plugin, false);
              widget.onHidden?.call();
            } on BridgeError catch (e) {
              if (mounted) setState(() => _error = e.message);
            }
          },
          child: Text('Hide ${widget.pluginName}'),
        ),
      ),
    );
  }

  /// In place of the panel while its plugin is stopped. Nothing of the
  /// plugin's to press.
  Widget _stoppedBody(BuildContext context, PluginStoppedDto why) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final name = widget.pluginName;
    return ListView(
      padding: EdgeInsets.all(sizes.gap),
      children: [
        Text('$name has stopped', style: sizes.rowTitle(theme.textTheme)),
        SizedBox(height: sizes.gapSmall),
        Text(
          why.lowStorage
              ? 'Storage on this device is nearly full, so Dhruva stopped '
                    'its plugins to keep the alarms safe. Free up space and '
                    '$name starts again by itself.'
              : stateWords(why.state, why.reason),
          style: sizes.rowDetail(theme.textTheme),
        ),
        if (!why.lowStorage) ...[
          SizedBox(height: sizes.gap),
          Align(
            alignment: Alignment.centerLeft,
            child: OutlinedButton(
              key: const Key('pluginPanelPlugins'),
              style: OutlinedButton.styleFrom(
                minimumSize: Size(sizes.buttonMinWidth, sizes.button),
              ),
              onPressed: () => unawaited(
                openPlace<void>(context, (_) => PluginsScreen(api: widget.api)),
              ),
              child: const Text('Plugins'),
            ),
          ),
        ],
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final ctx = PanelContext(
      act: _act,
      cancelJob: (job) => widget.api.pluginCancelJob(widget.plugin, job),
      bearings: widget.bearings,
      magnetic: _magnetic,
      pickPlace: widget.pickPlace,
      pickArea: widget.pickArea,
      areaFromView: widget.viewArea != null,
      units: widget.units,
      live: widget.live,
      plugin: widget.plugin,
    );
    final title = widget.title;
    final items = _items;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.fromLTRB(
            sizes.gap,
            sizes.gapSmall,
            sizes.gapSmall,
            0,
          ),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      widget.pluginName,
                      key: const Key('pluginPanelName'),
                      style: theme.textTheme.titleLarge?.copyWith(
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                    if (title != null &&
                        title.isNotEmpty &&
                        title != widget.pluginName)
                      Text(title, style: theme.textTheme.titleSmall),
                  ],
                ),
              ),
              if (widget.mobInHeader && MobScope.maybeOf(context) != null) ...[
                const MobHeaderButton(),
                SizedBox(width: sizes.gapSmall),
              ],
              if (widget.onClose != null)
                IconButton(
                  key: const Key('pluginPanelClose'),
                  tooltip: 'Close',
                  constraints: BoxConstraints(
                    minWidth: sizes.tapFloor,
                    minHeight: sizes.tapFloor,
                  ),
                  icon: const Icon(Icons.close),
                  onPressed: widget.onClose,
                ),
            ],
          ),
        ),
        if (_error != null)
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.gap),
            child: Text(
              _error!,
              key: const Key('pluginPanelError'),
              style: theme.textTheme.bodyMedium?.copyWith(
                color: theme.extension<DhruvaColors>()!.warning,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        Expanded(
          child: _stopped != null
              ? _stoppedBody(context, _stopped!)
              : _tree == null
              ? Padding(
                  padding: EdgeInsets.all(sizes.gap),
                  child: Text(
                    'Nothing to show. The plugin may be off.',
                    style: sizes.rowDetail(theme.textTheme),
                  ),
                )
              : ListView.builder(
                  padding: EdgeInsets.symmetric(horizontal: sizes.gap),
                  itemCount: items.length + (widget.hideButton ? 1 : 0),
                  itemBuilder: (context, i) {
                    if (i == items.length) return _hide(context);
                    PanelStats.built++;
                    final item = items[i];
                    final n = item.node;
                    if (n == null) return OffReason(item.reason ?? '');
                    // A section's own row is its title: its children follow
                    // as rows of their own.
                    if (n.kind == UiKindDto.section) {
                      return SectionHeading(n.label ?? '');
                    }
                    return buildPanelNode(n, ctx, off: item.off);
                  },
                ),
        ),
      ],
    );
  }
}

/// The panel beside the chart: [DhruvaSizes.panelWidth] wide (at most 60% of
/// the room), with a close button.
class PluginSidePanel extends StatelessWidget {
  const PluginSidePanel({
    super.key,
    this.availableWidth = double.infinity,
    required this.api,
    required this.plugin,
    required this.pluginName,
    required this.panel,
    this.title,
    required this.bearings,
    required this.onClose,
    this.pickPlace,
    this.pickArea,
    this.viewArea,
    this.units = const PanelUnits(),
    this.live,
    this.hideButton = false,
  });

  final LiveValues? live;
  final bool hideButton;
  final ViewAreaController? viewArea;
  final double availableWidth;
  final EngineApi api;
  final String plugin;
  final String pluginName;
  final String panel;
  final String? title;
  final BearingMode bearings;
  final VoidCallback onClose;
  final PickPlace? pickPlace;
  final Future<GeoBoxDto?> Function(GeoBoxDto? initial)? pickArea;
  final PanelUnits units;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    return SizedBox(
      key: const Key('pluginSidePanel'),
      width: math.min(DhruvaSizes.of(context).panelWidth, 0.6 * availableWidth),
      child: Material(
        color: colors.panel,
        child: PluginPanelView(
          api: api,
          plugin: plugin,
          pluginName: pluginName,
          panel: panel,
          title: title,
          bearings: bearings,
          onClose: onClose,
          pickPlace: pickPlace,
          pickArea: pickArea,
          viewArea: viewArea,
          units: units,
          live: live,
          hideButton: hideButton,
          onHidden: onClose,
        ),
      ),
    );
  }
}

/// A panel as a bottom sheet, at most `sheetMaxScreenFraction` of the screen
/// tall, so the strips at the top stay in view. Its header carries the MOB
/// button, as every sheet's does.
Future<void> showPluginPanelSheet(
  BuildContext context, {
  required EngineApi api,
  required String plugin,
  required String pluginName,
  required String panel,
  String? title,
  required BearingMode bearings,
  PickPlace? pickPlace,
  Future<GeoBoxDto?> Function(GeoBoxDto? initial)? pickArea,
  PanelUnits units = const PanelUnits(),
  LiveValues? live,
  bool hideButton = false,
}) {
  final sizes = DhruvaSizes.of(context);
  final height =
      MediaQuery.sizeOf(context).height * sizes.sheetMaxScreenFraction;
  return showBesideStrips<void>(
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(maxHeight: height),
    builder: (sheet) => SizedBox(
      key: const Key('pluginPanelSheet'),
      height: height,
      child: PluginPanelView(
        api: api,
        plugin: plugin,
        pluginName: pluginName,
        panel: panel,
        title: title,
        bearings: bearings,
        mobInHeader: true,
        onClose: () => Navigator.of(sheet).pop(),
        // The sheet covers the chart: it closes while a place is picked or
        // the box is drawn.
        pickPlace: pickPlace == null
            ? null
            : (node) {
                Navigator.of(sheet).pop();
                return pickPlace(node);
              },
        pickArea: pickArea == null
            ? null
            : (initial) {
                Navigator.of(sheet).pop();
                return pickArea(initial);
              },
        units: units,
        live: live,
        hideButton: hideButton,
        onHidden: () => Navigator.of(sheet).pop(),
      ),
    ),
  );
}
