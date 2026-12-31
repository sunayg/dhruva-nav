// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's panel: the tree the engine holds, shown with Dhruva's own
/// widgets. The tree is flattened (columns and sections vanish) into a list
/// built lazily, so a big panel costs only what is on screen. Opens beside
/// the chart when the screen is wide enough, else in the panel over the live
/// chart (see [ChartPanel]). The panel always shows the plugin's name.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/chart_panel.dart';
import '../layout/places.dart';
import '../mob/mob_scope.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/fade_edge.dart';
import '../widgets/icon_title.dart';
import 'off_frame.dart';
import 'panel_rows.dart';
import 'panel_units.dart';
import 'panel_widgets.dart';
import 'place_pick.dart' show PickPlace;
import 'plugin_icon.dart';
import 'plugin_layers_list.dart';
import 'plugin_settings_page.dart';
import 'plugin_widgets.dart' show stateWords;
import 'plugins_screen.dart';
import 'view_area.dart';

/// Counts the node widgets built, so a test can show a big panel is lazy.
abstract final class PanelStats {
  @visibleForTesting
  static int built = 0;
}

/// Lets the chart screen take a panel one page back, on the system's Back
/// or Escape. [go] is null on a panel's first page.
class PanelBack {
  Object? _owner;
  VoidCallback? _go;
  VoidCallback? get go => _go;

  void _set(Object owner, VoidCallback? go) {
    _owner = owner;
    _go = go;
  }

  /// A panel that has gone; one that took its place keeps its own.
  void _clear(Object owner) {
    if (!identical(_owner, owner)) return;
    _owner = null;
    _go = null;
  }
}

/// The button a plugin marks as its page's way back (hint `nav` = `back`).
bool _isBack(PanelItem i) =>
    i.node != null &&
    i.node!.kind == UiKindDto.button &&
    hasHint(i.node!, 'nav', 'back');

/// A button or a switch the plugin puts behind the header's ⋯ (hint `nav` =
/// `more`).
bool _isMore(PanelItem i) =>
    i.node != null &&
    (i.node!.kind == UiKindDto.button || i.node!.kind == UiKindDto.toggle) &&
    hasHint(i.node!, 'nav', 'more');

/// The page's title: the back button's label, less the arrow a plugin puts
/// there for an app that draws the button in the page.
String _pageTitle(UiNodeDto back) =>
    (back.label ?? '').replaceFirst(RegExp(r'^‹\s*'), '');

/// One line of figures for a low panel: the values of the first rows drawn
/// big, or null without them.
String? panelSummary(UiNodeDto tree, String Function(UiCellDto) text) {
  UiNodeDto? big(UiNodeDto n) {
    if (n.kind == UiKindDto.rows && hasHint(n, 'look', 'big')) return n;
    for (final c in n.children) {
      if (big(c) case final found?) return found;
    }
    return null;
  }

  final values = [
    for (final r in big(tree)?.pickRows ?? const <UiRowDto>[])
      if (r.value case final v?) text(v),
  ].where((v) => v.isNotEmpty);
  return values.isEmpty ? null : values.join(' · ');
}

/// Whether a panel opens beside the chart, given the width of the chart
/// page (the screen less any strips column beside it): when there is room
/// for two panels, so the chart always keeps at least a panel's width.
/// Else it is over the chart.
bool panelBesideChart(BuildContext context, double pageWidth) =>
    pageWidth >= 2 * DhruvaSizes.of(context).panelWidth;

class PluginPanelView extends StatefulWidget {
  const PluginPanelView({
    super.key,
    required this.api,
    required this.plugin,
    required this.pluginName,
    this.icon,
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
    this.onActed,
    this.picking,
    this.back,
    this.popsBack = false,
  });

  /// Told how to go a page back, while there is a page to go back to.
  final PanelBack? back;

  /// The panel is a route of its own (over the chart, or a sheet): the system's Back goes a
  /// page back before it closes it.
  final bool popsBack;

  /// The position field a place is being picked for on the chart.
  final String? picking;

  final EngineApi api;
  final String plugin;

  /// Ages and field values in the panel's rows and tables.
  final LiveValues? live;

  /// A person pressed something in the panel.
  final VoidCallback? onActed;

  /// The chart picks the area of this panel; see [ViewAreaController].
  final ViewAreaController? viewArea;

  /// The plugin's name: the header's words when the panel has no title of
  /// its own, and always read out with them.
  final String pluginName;

  /// The icon name the plugin asks for; see [pluginIcon].
  final String? icon;
  final String panel;

  /// The panel's own title, shown in the header.
  final String? title;
  final BearingMode bearings;
  final VoidCallback? onClose;

  /// Only over the chart (the side panel sits beside the chart's own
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

  final _scroll = ScrollController();

  /// The body's height when last in view: a low panel keeps it laid out so,
  /// so that the list stays where it was.
  double? _bodyHeight;

  /// Which page the tree shows: a plugin's pages all come as one tree, so
  /// a page is known by its first item.
  String? _page;

  /// A page this long stays built as it scrolls, so it never loses what its
  /// widgets hold by getting shorter and longer.
  static const _shortItems = 20;
  bool _long = false;

  /// The answer's figures, to measure how far down they reach.
  final _figures = GlobalKey();
  double _figuresEnd = 0;

  /// The pinned item, and how tall it was when last laid out.
  String? _pinId;
  double? _pinHeight;

  /// Why there is no panel: the engine stopped the plugin.
  PluginStoppedDto? _stopped;

  /// Listed in the Menu: the plugin's own screen.
  bool _menuPanel = false;

  /// The plugin declares a settings form.
  bool _hasForm = false;

  /// The settings form is shown in place of the plugin's page.
  bool _settings = false;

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
        !identical(old.api, widget.api) ||
        !identical(old.viewArea, widget.viewArea)) {
      if (old.plugin != widget.plugin || old.panel != widget.panel) {
        _settings = false;
      }
      _read();
    }
  }

  @override
  void dispose() {
    _sub?.cancel();
    widget.live?.removeListener(_liveChanged);
    widget.back?._clear(this);
    _scroll.dispose();
    super.dispose();
  }

  void _onEvent(EngineEventDto e) {
    if (e.kind != EngineEventKind.plugins || !mounted) return;
    final p = e.plugin;
    if (p == null) return;
    if (p.plugin != widget.plugin) return;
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
    final info = _readInfo();
    _stopped = info?.stopped;
    _menuPanel = info?.menu ?? false;
    _hasForm = false;
    try {
      _hasForm = widget.api.pluginSettingsSchema(widget.plugin) != null;
    } catch (e) {
      debugPrint('Could not read the settings: $e');
    }
    if (_stopped != null) {
      _tree = null;
      _error = null;
    }
    final t = _tree;
    _items = t == null ? const [] : flattenPanel(t);
    _startNewPageAtTop();
    if (widget.viewArea case final view?) {
      // It may move the chart: not while this frame is built.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) view.tree(t);
      });
    }
  }

  /// The list itself is kept, so a field on the page keeps what is typed.
  void _startNewPageAtTop() {
    final back = _items.where(_isBack).firstOrNull?.node;
    final first = _items
        .where((i) => i.node != null && !_isBack(i))
        .firstOrNull;
    if (first == null) return;
    final page =
        '${widget.plugin}/${widget.panel}/${back?.label}/${first.node!.id}';
    final turned = _page != null && _page != page;
    _page = page;
    if (turned) _long = false;
    if (!turned) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _scroll.hasClients) _scroll.jumpTo(0);
    });
  }

  PluginPanelInfoDto? _readInfo() {
    try {
      return widget.api
          .pluginPanels()
          .where((p) => p.plugin == widget.plugin && p.panel == widget.panel)
          .firstOrNull;
    } catch (e) {
      debugPrint('Could not read the panels: $e');
      return null;
    }
  }

  Future<void> _act(String node, UiActionDto a, {String? saves}) async {
    widget.onActed?.call();
    try {
      if (widget.viewArea case final view?) {
        // The box framed now goes first.
        await view.flush();
        view.acted();
      }
      if (saves == null) {
        await widget.api.pluginUi(widget.plugin, widget.panel, node, a);
      } else {
        await widget.api.pluginPressSave(
          widget.plugin,
          widget.panel,
          node,
          saves,
        );
      }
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

  /// The page's lesser actions, behind the header's ⋯.
  Widget _moreButton(List<PanelItem> more) {
    final sizes = DhruvaSizes.of(context);
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    return PopupMenuButton<UiNodeDto>(
      key: const Key('pluginPanelMore'),
      tooltip: 'More',
      // Not inside the panel over the chart, which would cut it off.
      useRootNavigator: ChartPanelScope.maybeOf(context) != null,
      icon: const Icon(Icons.more_horiz),
      style: IconButton.styleFrom(minimumSize: Size.square(sizes.tapFloor)),
      onSelected: (n) => unawaited(
        _act(
          n.id,
          n.kind == UiKindDto.toggle
              ? UiActionDto(kind: UiActionKind.setBool, on_: !(n.on_ ?? false))
              : const UiActionDto(kind: UiActionKind.press),
        ),
      ),
      itemBuilder: (_) => [
        for (final i in more)
          if (i.node case final n?)
            if (n.kind == UiKindDto.toggle)
              PopupMenuItem(
                key: Key('panelMore_${n.id}'),
                value: n,
                height: sizes.tapFloor,
                enabled: !i.off && n.off == null,
                // The tick at the end, so all the words line up.
                child: Semantics(
                  checked: n.on_ ?? false,
                  child: Row(
                    children: [
                      Expanded(child: Text(n.label ?? '')),
                      if (n.on_ ?? false) ...[
                        SizedBox(width: sizes.gap),
                        const Icon(Icons.check),
                      ],
                    ],
                  ),
                ),
              )
            else
              PopupMenuItem(
                key: Key('panelMore_${n.id}'),
                value: n,
                height: sizes.tapFloor,
                enabled: !i.off && n.off == null,
                child: Text(
                  n.label ?? '',
                  style: n.buttonStyle == ButtonStyleDto.danger
                      ? TextStyle(color: colors.mob)
                      : null,
                ),
              ),
      ],
    );
  }

  /// What the person sets about the plugin's drawing, in the plugin's own
  /// screen, and scrolls with it. Always one item, so the rows keep their
  /// places. First on every page; for a drawing that goes with the panel
  /// only its layers are left to set, and they stand last on the first page.
  Widget get _lead => _KeptAlive(
    key: const Key('pluginPanelLead'),
    child: _menuPanel
        ? PluginChartControls(api: widget.api, plugin: widget.plugin)
        : const SizedBox.shrink(),
  );

  bool get _goesWithPanel {
    final t = _tree;
    return t != null && hasHint(t, 'on-chart', 'while-open');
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
        _lead,
        Text('$name has stopped', style: sizes.rowTitle(theme.textTheme)),
        SizedBox(height: sizes.gapSmall),
        Text(
          why.lowStorage
              ? 'Storage nearly full. Plugins are stopped to protect the '
                    'alarms. Free up space to restart them.'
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
                openPlace<void>(
                  // A page of the app's, never one inside the panel.
                  ChartPanelScope.maybeOf(context) == null
                      ? context
                      : Navigator.of(context, rootNavigator: true).context,
                  (_) => PluginsScreen(api: widget.api),
                ),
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
      picking: widget.picking,
    );
    final title = widget.title;
    final name = widget.pluginName;
    final back = _items.where(_isBack).firstOrNull;
    final items = [
      for (final i in _items)
        if (!_isBack(i) && !_isMore(i)) i,
    ];
    final more = _items.where(_isMore).toList();
    final form = _settings && _stopped == null;
    final VoidCallback? goBack = form
        ? () => setState(() => _settings = false)
        : back != null && !back.off && back.node!.off == null
        ? () => unawaited(
            _act(back.node!.id, const UiActionDto(kind: UiActionKind.press)),
          )
        : null;
    widget.back?._set(this, goBack);
    final subPage = form || back != null;
    final heading = form
        ? 'Settings'
        : back != null
        ? _pageTitle(back.node!)
        : title == null || title.isEmpty
        ? name
        : title;
    final settings = _menuPanel && _hasForm && !subPage
        ? OutlinedButton(
            key: const Key('pluginPanelSettings'),
            style: OutlinedButton.styleFrom(
              minimumSize: Size(sizes.buttonMinWidth, sizes.button),
              tapTargetSize: MaterialTapTargetSize.padded,
            ),
            onPressed: () => setState(() => _settings = true),
            child: const Text('Settings'),
          )
        : null;
    final panel = ChartPanelScope.maybeOf(context);
    final low = panel?.isLow ?? false;
    final Widget header = Padding(
      padding: EdgeInsets.fromLTRB(
        sizes.gap,
        sizes.gapSmall,
        sizes.gapSmall,
        0,
      ),
      // Beside the title when there is room for both, else under it.
      child: LayoutBuilder(
        builder: (context, box) {
          // MOB, over the chart, takes its width first.
          final taken =
              ChartPanelScope.maybeOf(context) != null && widget.mobInHeader
              ? sizes.mobButton
              : 0.0;
          final beside =
              box.maxWidth - taken >=
              MediaQuery.textScalerOf(context).scale(sizes.panelWidth - 40);
          final row = Row(
            children: [
              if (subPage) ...[
                IconButton(
                  key: const Key('pluginPanelBack'),
                  tooltip: 'Back',
                  constraints: BoxConstraints(
                    minWidth: sizes.tapFloor,
                    minHeight: sizes.tapFloor,
                  ),
                  icon: const Icon(Icons.arrow_back),
                  onPressed: goBack,
                ),
                SizedBox(width: sizes.pageHeaderPad),
              ],
              Expanded(
                // Over the chart the largest text stops growing, as in the
                // panel's own titles, so no word is broken beside MOB.
                child: MediaQuery.withClampedTextScaling(
                  maxScaleFactor: ChartPanelScope.maybeOf(context) != null
                      ? 1.5
                      : double.infinity,
                  child: IconTitle(
                    icon: subPage ? null : pluginIcon(widget.icon),
                    // Over the chart MOB takes width; the icon stays.
                    mayWrap: ChartPanelScope.maybeOf(context) != null,
                    title: heading,
                    titleKey: const Key('pluginPanelName'),
                    semanticsLabel: heading == name ? name : '$heading, $name',
                    // Large text in a narrow panel: a size down, so
                    // the header leaves the page its room.
                    style: beside
                        ? sizes.pageTitle(theme.textTheme)
                        : sizes.rowTitle(theme.textTheme),
                  ),
                ),
              ),
              if (more.isNotEmpty && !form) _moreButton(more),
              if (settings != null && beside) ...[
                if (ChartPanelScope.maybeOf(context) != null)
                  SizedBox(width: sizes.gapSmall),
                settings,
                SizedBox(width: sizes.gapSmall),
              ],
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
          );
          if (settings == null || beside) return row;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              row,
              // Never touching the title.
              if (ChartPanelScope.maybeOf(context) != null)
                SizedBox(height: sizes.gapSmall),
              settings,
            ],
          );
        },
      ),
    );
    final Widget? error = _error == null
        ? null
        : Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.gap),
            child: Text(
              _error!,
              key: const Key('pluginPanelError'),
              style: theme.textTheme.bodyMedium?.copyWith(
                color: theme.extension<DhruvaColors>()!.warning,
                fontWeight: FontWeight.w700,
              ),
            ),
          );
    final Widget body = _stopped != null
        ? _stoppedBody(context, _stopped!)
        : form
        ? SingleChildScrollView(
            padding: EdgeInsets.all(sizes.gap),
            child: PluginSettingsForm(api: widget.api, id: widget.plugin),
          )
        : _tree == null
        ? ListView(
            padding: EdgeInsets.all(sizes.gap),
            children: [
              _lead,
              Text(
                'Nothing to show. The plugin may be off.',
                style: sizes.rowDetail(theme.textTheme),
              ),
            ],
          )
        : _body(items, ctx, subPage);
    // Only the list says how tall it is; anything else gets half.
    final listed = _stopped == null && !form && _tree != null;
    final page = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: panel == null
          ? [header, ?error, Expanded(child: body)]
          : [
              ChartPanelHandle(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    header,
                    if (low) ?_lowLine(ctx),
                    ?error,
                    SizedBox(height: sizes.gapSmall),
                  ],
                ),
              ),
              Expanded(
                child: LayoutBuilder(
                  builder: (context, box) => Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Expanded(
                        child: _held(
                          low,
                          listed
                              ? body
                              : ChartPanelContent(whole: false, child: body),
                        ),
                      ),
                      // Never more than there is, also the frame before the
                      // panel has made room for it.
                      ConstrainedBox(
                        constraints: BoxConstraints(maxHeight: box.maxHeight),
                        child: SingleChildScrollView(
                          child: ChartPanelPinned(
                            shown: low,
                            child: _lowPin(ctx),
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
    );
    if (!widget.popsBack) return page;
    return PopScope(
      canPop: goBack == null,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) goBack?.call();
      },
      child: page,
    );
  }

  /// Under the title of a low panel: the answer's figures, or why there is
  /// none.
  Widget? _lowLine(PanelContext ctx) {
    final sizes = DhruvaSizes.of(context);
    final tree = _tree;
    final words = _stopped != null
        ? '${widget.pluginName} has stopped'
        : tree == null
        ? null
        : panelSummary(
            tree,
            CellContext(
              units: ctx.units,
              bearings: ctx.bearings,
              magnetic: ctx.magnetic,
              live: ctx.live,
              plugin: widget.plugin,
            ).rowText,
          );
    if (words == null) return null;
    return Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.gap),
      // Wraps, never cut; the largest text stops growing as the title's does.
      child: MediaQuery.withClampedTextScaling(
        maxScaleFactor: 1.5,
        child: Text(
          words,
          key: const Key('pluginPanelSummary'),
          style: Theme.of(context).textTheme.titleMedium,
        ),
      ),
    );
  }

  /// The body over the chart: out of sight while the panel is low, and laid
  /// out as it was, so it keeps its place.
  Widget _held(bool low, Widget body) => LayoutBuilder(
    builder: (context, box) {
      if (!low) _bodyHeight = box.maxHeight;
      final height = low
          ? _bodyHeight ?? DhruvaSizes.of(context).panelWidth
          : box.maxHeight;
      return ClipRect(
        child: OverflowBox(
          alignment: Alignment.topCenter,
          minHeight: height,
          maxHeight: height,
          child: Offstage(
            offstage: low,
            child: ExcludeFocus(
              excluding: low,
              child: TickerMode(
                enabled: !low,
                child: FadeEdge(child: body),
              ),
            ),
          ),
        ),
      );
    },
  );

  /// The pinned button for a low panel, whose list is out of sight.
  Widget _lowPin(PanelContext ctx) {
    final sizes = DhruvaSizes.of(context);
    final pin = _items
        .where((i) => i.node != null && hasHint(i.node!, 'pin', 'bottom'))
        .firstOrNull;
    if (pin == null || _settings || _stopped != null) {
      return const SizedBox.shrink();
    }
    return Padding(
      padding: EdgeInsets.fromLTRB(sizes.gap, 0, sizes.gap, sizes.gapSmall),
      child: buildPanelNode(pin.node!, ctx, off: pin.off),
    );
  }

  /// The panel's items in a lazy list, but for the one the plugin pins
  /// (hint `pin` = `bottom`), which sits under it while that leaves the list
  /// at least half the room.
  Widget _body(List<PanelItem> items, PanelContext ctx, bool subPage) {
    final sizes = DhruvaSizes.of(context);
    final padding = EdgeInsets.symmetric(horizontal: sizes.gap);
    final pin = items
        .where((i) => i.node != null && hasHint(i.node!, 'pin', 'bottom'))
        .firstOrNull;
    if (pin?.node?.id != _pinId) {
      _pinId = pin?.node?.id;
      _pinHeight = null;
    }
    final figures = items
        .where(
          (i) =>
              i.node?.kind == UiKindDto.rows && hasHint(i.node!, 'look', 'big'),
        )
        .firstOrNull;
    Widget item(PanelItem item) {
      PanelStats.built++;
      final n = item.node;
      if (n == null) return OffReason(item.reason ?? '');
      // A section's own row is its title: its children follow as rows of
      // their own (unless it is pinned, and so kept whole).
      if (n.kind == UiKindDto.section && !hasHint(n, 'pin', 'bottom')) {
        return SectionHeading(n.label ?? '');
      }
      final w = buildPanelNode(n, ctx, off: item.off);
      if (item == figures) return KeyedSubtree(key: _figures, child: w);
      return item == pin ? _Measured(onHeight: _pinMeasured, child: w) : w;
    }

    return LayoutBuilder(
      builder: (context, box) {
        // Over the chart the panel opens tall enough for the figures, so the
        // button may take more than half beside them.
        final inPanel = ChartPanelScope.maybeOf(context) != null;
        if (inPanel) _keepFigures(figures != null);
        final pinned =
            pin != null &&
            (_pinHeight == null ||
                _pinHeight! <= box.maxHeight / 2 ||
                (inPanel &&
                    _figuresEnd > 0 &&
                    _pinHeight! + _figuresEnd <= box.maxHeight + 0.5));
        final list = pinned
            ? [
                for (final i in items)
                  if (i != pin) i,
              ]
            : items;
        final count = list.length + (_goesWithPanel && subPage ? 0 : 1);
        Widget row(int i) => _goesWithPanel
            ? (i < list.length ? item(list[i]) : _lead)
            : i == 0
            ? _lead
            : item(list[i - 1]);
        _long = _long || count > _shortItems;
        // Over the chart a short page is laid out whole, so that the panel
        // is no taller than it.
        final whole = inPanel && !_long;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: ListView.builder(
                controller: _scroll,
                padding: whole ? EdgeInsets.zero : padding,
                itemCount: whole ? 1 : count,
                itemBuilder: (context, i) => !inPanel
                    ? row(i)
                    : ChartPanelContent(
                        whole: whole,
                        child: whole
                            ? Padding(
                                padding: padding,
                                child: Column(
                                  crossAxisAlignment:
                                      CrossAxisAlignment.stretch,
                                  children: [
                                    for (var j = 0; j < count; j++) row(j),
                                  ],
                                ),
                              )
                            : row(i),
                      ),
              ),
            ),
            if (pinned)
              ConstrainedBox(
                constraints: BoxConstraints(maxHeight: box.maxHeight),
                child: ClipRect(
                  child: Padding(padding: padding, child: item(pin)),
                ),
              ),
          ],
        );
      },
    );
  }

  /// Tells the panel how much of the list must be in view at half.
  void _keepFigures(bool any) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      var end = _figuresEnd;
      if (!any) {
        end = 0;
      } else if (_figures.currentContext?.findRenderObject()
          case final RenderBox box when box.hasSize) {
        final list = RenderAbstractViewport.maybeOf(box);
        if (list == null) return;
        end = list.getOffsetToReveal(box, 0).offset + box.size.height;
      }
      if (end != _figuresEnd) setState(() => _figuresEnd = end);
      ChartPanelScope.keep(context, end);
    });
  }

  void _pinMeasured(double height) {
    if (height == _pinHeight) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && height != _pinHeight) setState(() => _pinHeight = height);
    });
  }
}

/// Keeps what is folded open while it is scrolled out of view.
class _KeptAlive extends StatefulWidget {
  const _KeptAlive({super.key, required this.child});

  final Widget child;

  @override
  State<_KeptAlive> createState() => _KeptAliveState();
}

class _KeptAliveState extends State<_KeptAlive>
    with AutomaticKeepAliveClientMixin {
  @override
  bool get wantKeepAlive => true;

  @override
  Widget build(BuildContext context) {
    super.build(context);
    return widget.child;
  }
}

/// Says how tall its child wants to be, however little room there is.
class _Measured extends SingleChildRenderObjectWidget {
  const _Measured({required this.onHeight, required Widget super.child});

  final ValueChanged<double> onHeight;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderMeasured(onHeight);

  @override
  void updateRenderObject(BuildContext context, _RenderMeasured render) =>
      render.onHeight = onHeight;
}

class _RenderMeasured extends RenderProxyBox {
  _RenderMeasured(this.onHeight);

  ValueChanged<double> onHeight;

  @override
  void performLayout() {
    final child = this.child!;
    child.layout(
      constraints.copyWith(minHeight: 0, maxHeight: double.infinity),
      parentUsesSize: true,
    );
    size = constraints.constrain(child.size);
    onHeight(child.size.height);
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
    this.icon,
    required this.panel,
    this.title,
    required this.bearings,
    required this.onClose,
    this.pickPlace,
    this.pickArea,
    this.viewArea,
    this.units = const PanelUnits(),
    this.live,
    this.onActed,
    this.picking,
    this.back,
  });

  final PanelBack? back;
  final String? picking;
  final VoidCallback? onActed;
  final LiveValues? live;
  final ViewAreaController? viewArea;
  final double availableWidth;
  final EngineApi api;
  final String plugin;
  final String pluginName;
  final String? icon;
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
          icon: icon,
          panel: panel,
          title: title,
          bearings: bearings,
          onClose: onClose,
          pickPlace: pickPlace,
          pickArea: pickArea,
          viewArea: viewArea,
          units: units,
          live: live,
          onActed: onActed,
          picking: picking,
          back: back,
        ),
      ),
    );
  }
}
