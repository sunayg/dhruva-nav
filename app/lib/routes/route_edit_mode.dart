// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../engine/ids.dart';
import '../layout/wide.dart';
import '../map/overlays.dart';
import '../marks/mark_here.dart';
import '../settings/ui_prefs.dart';
import '../widgets/instrument_strip.dart';
import '../theme.dart';
import '../widgets/quiet_row.dart' show MainButton;
import '../widgets/side_strips.dart' show ScrollWithCue;
import 'leg_text.dart';

/// The route being built or edited on the chart. Route points are copies
/// of positions with ids of their own, never links to marks.
class RouteEdit extends ChangeNotifier {
  RouteEdit({String? id, this.name, List<WaypointDto> points = const []})
    : id = id ?? newId(),
      isNew = id == null,
      points = List.of(points);

  final String id;

  /// A route being drawn, not a saved one opened for editing.
  final bool isNew;

  /// Null for a new route: [toRoute] then names it "Route" plus the time.
  final String? name;
  final List<WaypointDto> points;

  /// The points before each change, the oldest first. It starts empty, so
  /// undo never goes back past a saved route as it was opened.
  final _before = <List<WaypointDto>>[];

  /// The next move is a new change: a drag has begun and not yet moved its
  /// point, or Undo was pressed while it went on.
  bool _dragging = false;

  bool get canUndo => _before.isNotEmpty;

  /// The point picked to be deleted; null when none is.
  int? get selected => _selected;
  int? _selected;

  void select(int? i) {
    final next = i != null && i >= 0 && i < points.length ? i : null;
    if (next == _selected) return;
    _selected = next;
    notifyListeners();
  }

  void _record() {
    _before.add(List.of(points));
    _dragging = false;
  }

  void add(LatLng at) {
    _record();
    points.add(
      WaypointDto(
        id: newId(),
        name: 'WP${points.length + 1}',
        pos: LatLonDto(lat: at.latitude, lon: at.longitude),
      ),
    );
    notifyListeners();
  }

  /// A drag begins: all its moves are one change.
  void beginMove() => _dragging = true;

  void move(int i, LatLng to) {
    // The point may have gone while a finger was still on it.
    if (i >= points.length) return;
    if (_dragging) _record();
    final p = points[i];
    points[i] = WaypointDto(
      id: p.id,
      name: p.name,
      pos: LatLonDto(lat: to.latitude, lon: to.longitude),
    );
    notifyListeners();
  }

  void removeAt(int i) {
    _record();
    points.removeAt(i);
    if (_selected case final sel?) {
      _selected = sel == i ? null : (sel > i ? sel - 1 : sel);
    }
    notifyListeners();
  }

  /// Takes back the last change, whatever it was. The selection stays with
  /// its point, and clears if that point goes.
  void undo() {
    if (_before.isEmpty) return;
    final sel = _selected;
    final id = sel == null ? null : points[sel].id;
    points
      ..clear()
      ..addAll(_before.removeLast());
    // A finger may still be on a point: its next move is recorded.
    _dragging = true;
    final at = points.indexWhere((p) => p.id == id);
    _selected = at < 0 ? null : at;
    notifyListeners();
  }

  /// The legs read so far, by their ends: a drag reads only the two that
  /// move.
  var _legNm = <(LatLonDto, LatLonDto), double>{};

  /// The sum of the legs, as the engine measures them.
  double lengthNm(EngineApi api) {
    var total = 0.0;
    final read = <(LatLonDto, LatLonDto), double>{};
    for (var i = 1; i < points.length; i++) {
      final leg = (points[i - 1].pos, points[i].pos);
      total += read[leg] =
          _legNm[leg] ?? api.rangeBearing(leg.$1, leg.$2).distanceNm;
    }
    _legNm = read;
    return total;
  }

  RouteDto toRoute(DateTime now) => RouteDto(
    id: id,
    name: name ?? 'Route ${stampText(now)}',
    points: List.of(points),
  );
}

/// The points of a route under edit: each one a 48 dp touch target. Drag
/// moves it, a tap selects it: it is then drawn filled.
class RouteEditLayer extends StatelessWidget {
  const RouteEditLayer({super.key, required this.edit});

  final RouteEdit edit;

  void _drag(MapCamera camera, int i, Offset by) {
    final from = camera.latLngToScreenOffset(toLatLng(edit.points[i].pos));
    edit.move(i, camera.screenOffsetToLatLng(from + by));
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final camera = MapCamera.of(context);
    final gestures = MediaQuery.maybeGestureSettingsOf(context);
    final pts = edit.points;
    return Stack(
      children: [
        if (pts.length > 1)
          PolylineLayer(
            polylines: [
              Polyline(
                points: [for (final p in pts) toLatLng(p.pos)],
                strokeWidth: 5,
                color: scheme.primary,
                pattern: StrokePattern.dashed(segments: const [14, 8]),
              ),
            ],
          ),
        MarkerLayer(
          markers: [
            for (var i = 0; i < pts.length; i++)
              Marker(
                point: toLatLng(pts[i].pos),
                width: 48,
                height: 48,
                child: RawGestureDetector(
                  key: Key('editPoint$i'),
                  behavior: HitTestBehavior.opaque,
                  gestures: {
                    TapGestureRecognizer:
                        GestureRecognizerFactoryWithHandlers<
                          TapGestureRecognizer
                        >(TapGestureRecognizer.new, (t) {
                          t.onTap = () => edit.select(i);
                        }),
                    PointDragRecognizer:
                        GestureRecognizerFactoryWithHandlers<
                          PointDragRecognizer
                        >(PointDragRecognizer.new, (r) {
                          r
                            ..gestureSettings = gestures
                            ..onStart = ((_) => edit.beginMove())
                            ..onUpdate = (d) => _drag(camera, i, d.delta);
                        }),
                  },
                  child: NumberedDot(
                    number: i + 1,
                    highlighted: edit.selected == i,
                  ),
                ),
              ),
          ],
        ),
      ],
    );
  }
}

/// The bar while editing: Cancel, Undo and a large Done, under the total
/// length, the points and the last leg; with a point selected, its number,
/// Close and Delete. With [inSidebar] (a wide window) the same in the
/// sidebar, as a column: the route's name and total, its points with their
/// legs, and the same three buttons.
class RouteEditBar extends StatefulWidget {
  const RouteEditBar({
    super.key,
    required this.edit,
    required this.api,
    required this.onDone,
    required this.onCancel,
    this.inSidebar = false,
    this.atSide = false,
    this.chartTime,
    this.gaps = const [],
    this.bearings = BearingMode.trueOnly,
  });

  final RouteEdit edit;
  final EngineApi api;

  /// True, magnetic or both, for the leg bearing.
  final BearingMode bearings;

  final VoidCallback onDone;
  final VoidCallback onCancel;

  /// In the sidebar, as a column.
  final bool inSidebar;

  /// Down the left of a phone on its side, as a narrow column.
  final bool atSide;

  /// The chart time's words, while it is not now: the time bar is away.
  final String? chartTime;

  /// Where a layer's data has ended, by plugin: the time bar's warnings.
  final List<(String, String)> gaps;

  @override
  State<RouteEditBar> createState() => _RouteEditBarState();
}

class _RouteEditBarState extends State<RouteEditBar> {
  final _scroll = ScrollController();

  /// How many points the list showed at the last build, and the last one.
  int _shown = 0;
  String? _shownLast;

  /// The selected row, to bring it into view.
  final _selectedRow = GlobalKey();
  int? _shownSelected;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  RouteEdit get edit => widget.edit;

  /// What point [i] is called: its own name, if it has one that is more
  /// than the "WP2" the app gives.
  String _pointName(int i) {
    final name = edit.points[i].name;
    return name.isEmpty || RegExp(r'^WP\d+$').hasMatch(name)
        ? 'Point ${i + 1}'
        : name;
  }

  static String _count(int n) => n == 1 ? '1 point' : '$n points';

  /// The length of the route, or null with fewer than 2 points or no
  /// reading.
  String? _length() {
    if (edit.points.length < 2) return null;
    try {
      return '${InstrumentStrip.distance(edit.lengthNm(widget.api))} nm';
    } catch (_) {
      return null;
    }
  }

  /// Bearing and length of the leg that ends at point [i]. The magnetic
  /// value uses the variation at the leg's start point, worked out by the
  /// engine; null there (blackout) shows as "—°M".
  String? _leg(int i) {
    final pts = edit.points;
    try {
      final leg = legInfo(
        widget.api,
        pts[i - 1].pos,
        pts[i].pos,
        widget.bearings,
      );
      return '${leg.label} · ${InstrumentStrip.distance(leg.distanceNm)} nm';
    } catch (_) {
      return null;
    }
  }

  /// Cancel, Undo and Done in one row; where they do not fit (large
  /// text) Done goes under the other two, or all one under the other.
  Widget _buttons(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final sizes = DhruvaSizes.of(context);
      final theme = Theme.of(context).textTheme;
      // In the sidebar the three are one height with one text size; under
      // the chart Done stands out by its size too.
      final same = widget.inSidebar;
      final height = same ? sizes.bigButton : sizes.button;
      final big = same ? null : theme.headlineSmall?.fontSize;
      double wide(String words) {
        final painter = TextPainter(
          text: TextSpan(text: words, style: theme.labelLarge),
          textDirection: TextDirection.ltr,
          textScaler: MediaQuery.textScalerOf(context),
        )..layout();
        final width = painter.width;
        painter.dispose();
        return width;
      }

      // The two outlined buttons as they will be, and Done at no less
      // than two tap targets.
      final padding = 2 * sizes.gap;
      final icon = IconTheme.of(context).size ?? 24;
      final outlined =
          wide('Cancel') +
          padding +
          sizes.gapSmall +
          wide('Undo') +
          padding +
          icon +
          sizes.gapSmall;
      final oneRow =
          outlined + sizes.gapSmall + 2 * sizes.tapFloor <= box.maxWidth;
      final style = OutlinedButton.styleFrom(
        minimumSize: Size(sizes.tapFloor, height),
        padding: EdgeInsets.symmetric(horizontal: sizes.gap),
      );
      final cancel = OutlinedButton(
        key: const Key('cancelEditButton'),
        style: style,
        onPressed: widget.onCancel,
        child: const Text('Cancel'),
      );
      final undo = OutlinedButton.icon(
        key: const Key('undoPointButton'),
        style: style,
        onPressed: edit.canUndo ? edit.undo : null,
        icon: const Icon(Icons.undo),
        label: const Text('Undo'),
      );
      final done = MainButton(
        key: const Key('doneButton'),
        minimumSize: Size(
          oneRow ? sizes.tapFloor : sizes.editDoneWidth,
          sizes.bigButton,
        ),
        onPressed: edit.points.isEmpty ? null : widget.onDone,
        // The size alone: a whole style would take the button's colour.
        label: FittedBox(
          fit: BoxFit.scaleDown,
          child: Text(
            'Done',
            style: big == null ? null : TextStyle(fontSize: big),
          ),
        ),
      );
      if (oneRow) {
        return Row(
          children: [
            cancel,
            SizedBox(width: sizes.gapSmall),
            undo,
            SizedBox(width: sizes.gapSmall),
            Expanded(child: done),
          ],
        );
      }
      // Done under the other two: a row less than one under the other, so
      // more of the chart stays.
      if (outlined <= box.maxWidth) {
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [cancel, undo],
            ),
            SizedBox(height: sizes.gapSmall),
            done,
          ],
        );
      }
      return OverflowBar(
        alignment: MainAxisAlignment.spaceBetween,
        overflowAlignment: OverflowBarAlignment.end,
        spacing: sizes.gapSmall,
        overflowSpacing: sizes.gapSmall,
        children: [cancel, undo, done],
      );
    },
  );

  Widget _delete(BuildContext context, int i) {
    final sizes = DhruvaSizes.of(context);
    return OutlinedButton.icon(
      key: const Key('editSelectedDelete'),
      style: OutlinedButton.styleFrom(
        minimumSize: Size(sizes.tapFloor, sizes.button),
      ),
      onPressed: () => edit.removeAt(i),
      icon: const Icon(Icons.delete),
      label: const Text('Delete'),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: edit,
    builder: (context, _) => widget.inSidebar
        ? _column(context)
        : widget.atSide
        ? _side(context)
        : _row(context),
  );

  /// What the time bar would have warned of.
  Widget _warning(BuildContext context, Key key, String words) {
    final theme = Theme.of(context);
    return Text(
      words,
      key: key,
      textAlign: widget.atSide || !widget.inSidebar ? TextAlign.center : null,
      style: theme.textTheme.bodyMedium?.copyWith(
        color:
            theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error,
        fontWeight: FontWeight.bold,
      ),
    );
  }

  /// The chart time, while it is not now.
  Widget? _timeLine(BuildContext context) => switch (widget.chartTime) {
    final words? => _warning(context, const Key('editChartTime'), words),
    null => null,
  };

  /// Data that has ended.
  List<Widget> _gapLines(BuildContext context) => [
    for (final (plugin, words) in widget.gaps)
      _warning(context, Key('fieldGap_$plugin'), words),
  ];

  /// "Click" on a laptop's wide layout; a phone or tablet is tapped.
  String _tap(BuildContext context) =>
      isWide(context) && defaultTargetPlatform == TargetPlatform.linux
      ? 'Click'
      : 'Tap';

  /// The total, the points and the last leg, or the selected point.
  List<Widget> _words(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final selected = edit.selected;
    final n = edit.points.length;
    Widget line(String words, {Key? key, TextStyle? style}) => Text(
      words,
      key: key,
      textAlign: TextAlign.center,
      // Only the first words are large: the rest stays short (#129).
      style: style ?? text.bodyMedium,
    );
    final List<Widget> words;
    if (selected != null) {
      words = [
        line('Point ${selected + 1} of $n', style: text.titleLarge),
        line('Drag it to move'),
      ];
    } else {
      final length = _length();
      final leg = n < 2 ? null : _leg(n - 1);
      words = [
        line(
          n == 0
              ? '${_tap(context)} the chart to add points'
              : length ?? _count(n),
          key: const Key('editTotal'),
          style: text.titleLarge,
        ),
        if (length != null) line(_count(n)),
        if (leg != null) line('Last leg $leg', key: const Key('legBearing')),
        if (n == 1)
          line('Drag to move, ${_tap(context).toLowerCase()} to delete'),
      ];
    }
    final time = _timeLine(context);
    final gaps = _gapLines(context);
    // At the side the words scroll early: the total (or the point) is kept
    // above all but the warnings of missing data.
    // There it also stays on one line, a little smaller if it must, so half
    // of it is never faded out. (The hint with no points is a sentence.)
    final first = n == 0
        ? words.first
        : Padding(
            // Clear of the scroll bar.
            padding: EdgeInsets.symmetric(
              horizontal: DhruvaSizes.of(context).gapSmall,
            ),
            child: FittedBox(fit: BoxFit.scaleDown, child: words.first),
          );
    return widget.atSide
        ? [...gaps, first, ?time, ...words.skip(1)]
        : [?time, ...gaps, ...words];
  }

  /// Under the chart. The text has the bar's whole width, so on a phone it
  /// stays short and the chart keeps its room (#129).
  Widget _row(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final selected = edit.selected;
    final words = _words(context);
    return Material(
      color: Theme.of(context).scaffoldBackgroundColor,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Large text scrolls here rather than squeeze the chart.
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxHeight: math.max(
                    MediaQuery.sizeOf(context).height *
                        sizes.editTextMaxScreenFraction,
                    sizes.bigButton + sizes.gap,
                  ),
                ),
                // Faded, so a row that does not fit is not cut through.
                child: ScrollWithCue(
                  shrinkWrap: true,
                  fade: true,
                  background: Theme.of(context).scaffoldBackgroundColor,
                  // Side by side when they fit.
                  child: Wrap(
                    alignment: WrapAlignment.center,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: sizes.gap,
                    children: words,
                  ),
                ),
              ),
              SizedBox(height: sizes.gapSmall),
              // As tall with a point selected, so the chart does not jump.
              ConstrainedBox(
                constraints: BoxConstraints(minHeight: sizes.bigButton),
                child: selected == null
                    ? _buttons(context)
                    : OverflowBar(
                        alignment: MainAxisAlignment.spaceBetween,
                        overflowAlignment: OverflowBarAlignment.end,
                        spacing: sizes.gapSmall,
                        overflowSpacing: sizes.gapSmall,
                        children: [
                          OutlinedButton(
                            key: const Key('editSelectedClose'),
                            style: OutlinedButton.styleFrom(
                              minimumSize: Size(
                                sizes.editCancelWidth,
                                sizes.button,
                              ),
                            ),
                            onPressed: () => edit.select(null),
                            child: const Text('Close'),
                          ),
                          _delete(context, selected),
                        ],
                      ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// Down the side: the words at the top, scrolling if they are long, and
  /// the buttons one under the other at the bottom, Done last.
  Widget _side(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final selected = edit.selected;
    final style = OutlinedButton.styleFrom(
      minimumSize: Size(sizes.tapFloor, sizes.button),
      padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
    );
    // As wide as the longest label asks, so none is cut or wrapped.
    double labelWidth(String words) {
      final painter = TextPainter(
        text: TextSpan(text: words, style: theme.textTheme.labelLarge),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      final width = painter.width.ceilToDouble();
      painter.dispose();
      return width;
    }

    final icon = (IconTheme.of(context).size ?? 24) + sizes.gapSmall;
    final width = math.max(
      sizes.editSideWidth,
      [
            labelWidth('Cancel'),
            labelWidth('Undo') + icon,
            labelWidth('Delete') + icon,
          ].reduce(math.max) +
          2 * sizes.gap +
          2 * sizes.gapSmall,
    );
    final buttons = selected == null
        ? [
            OutlinedButton.icon(
              key: const Key('undoPointButton'),
              style: style,
              onPressed: edit.canUndo ? edit.undo : null,
              icon: const Icon(Icons.undo),
              label: const Text('Undo'),
            ),
            OutlinedButton(
              key: const Key('cancelEditButton'),
              style: style,
              onPressed: widget.onCancel,
              child: const Text('Cancel'),
            ),
            MainButton(
              key: const Key('doneButton'),
              minimumSize: Size(sizes.tapFloor, sizes.bigButton),
              onPressed: edit.points.isEmpty ? null : widget.onDone,
              label: FittedBox(
                fit: BoxFit.scaleDown,
                // The size alone: a whole style would take the button's colour.
                child: Text(
                  'Done',
                  style: TextStyle(
                    fontSize: theme.textTheme.headlineSmall?.fontSize,
                  ),
                ),
              ),
            ),
          ]
        : [
            OutlinedButton(
              key: const Key('editSelectedClose'),
              style: style,
              onPressed: () => edit.select(null),
              child: const Text('Close'),
            ),
            _delete(context, selected),
          ];
    final inner = width - 2 * sizes.gapSmall;
    return Material(
      color: theme.scaffoldBackgroundColor,
      child: SafeArea(
        right: false,
        child: SizedBox(
          width: width,
          child: Padding(
            padding: EdgeInsets.all(sizes.gapSmall),
            child: LayoutBuilder(
              builder: (context, box) => Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(
                    // Faded, not the "More below" bar: it would cover what
                    // little there is room for.
                    child: ScrollWithCue(
                      fade: true,
                      background: theme.scaffoldBackgroundColor,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: _words(context),
                      ),
                    ),
                  ),
                  SizedBox(height: sizes.gapSmall),
                  // Only a very low window with huge text shrinks them.
                  ConstrainedBox(
                    constraints: BoxConstraints(
                      maxHeight: math.max(0, box.maxHeight - sizes.gapSmall),
                    ),
                    child: FittedBox(
                      fit: BoxFit.scaleDown,
                      child: SizedBox(
                        width: inner,
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          spacing: sizes.gapSmall,
                          children: buttons,
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// One point in the sidebar's list. A tap selects it; the selected one
  /// has Delete under it.
  Widget _pointRow(BuildContext context, int i) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final on = edit.selected == i;
    final row = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        InkWell(
          onTap: () => edit.select(i),
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.tapFloor),
            child: Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall / 2),
              child: Row(
                children: [
                  // As wide filled or not, so the words do not shift.
                  SizedBox(
                    width: sizes.tapFloor,
                    child: NumberedDot(number: i + 1, highlighted: on),
                  ),
                  SizedBox(width: sizes.gapSmall),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(_pointName(i), style: theme.textTheme.titleMedium),
                        if (i > 0)
                          Text(
                            _leg(i) ?? 'No reading',
                            key: i == edit.points.length - 1
                                ? const Key('legBearing')
                                : null,
                            style: theme.textTheme.bodyMedium,
                          ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
        if (on)
          Padding(
            padding: EdgeInsets.only(bottom: sizes.gapSmall),
            child: _delete(context, i),
          ),
      ],
    );
    return KeyedSubtree(
      key: Key('editPointRow_$i'),
      child: on ? KeyedSubtree(key: _selectedRow, child: row) : row,
    );
  }

  /// Brings the selected point's row into view, after a tap on the chart.
  /// The list builds only the rows near the view, so it first jumps to
  /// about where the row is.
  void _showSelected(int i) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_scroll.hasClients || edit.selected != i) return;
      void ensure() {
        final row = _selectedRow.currentContext;
        if (row == null) return;
        // As little as shows the whole row.
        for (final policy in const [
          ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
          ScrollPositionAlignmentPolicy.keepVisibleAtStart,
        ]) {
          Scrollable.ensureVisible(row, alignmentPolicy: policy);
        }
      }

      if (_selectedRow.currentContext != null) return ensure();
      final position = _scroll.position;
      final last = edit.points.length - 1;
      _scroll.jumpTo(position.maxScrollExtent * (last == 0 ? 0 : i / last));
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && edit.selected == i) ensure();
      });
    });
  }

  Widget _column(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final pts = edit.points;
    final selected = edit.selected;
    // The newest point is the one at the bottom, in view: only when a point
    // is added. Any other change leaves the list where the person put it.
    final lastId = pts.isEmpty ? null : pts.last.id;
    if (pts.length > _shown && lastId != _shownLast) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_scroll.hasClients) {
          _scroll.jumpTo(_scroll.position.maxScrollExtent);
        }
      });
    }
    _shown = pts.length;
    _shownLast = lastId;
    if (selected != _shownSelected) {
      _shownSelected = selected;
      if (selected != null) _showSelected(selected);
    }
    final length = _length();
    return Material(
      color: Colors.transparent,
      child: Padding(
        padding: EdgeInsets.all(sizes.gapSmall),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // The title and its total at the page's usual left margin.
            Padding(
              padding: EdgeInsets.only(
                left: math.max(0, sizes.pagePad - sizes.gapSmall),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    edit.name ?? 'New route',
                    key: const Key('editRouteName'),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: sizes.pageTitle(theme.textTheme),
                  ),
                  Text(
                    pts.isEmpty
                        ? '${_tap(context)} the chart to add points'
                        : [?length, _count(pts.length)].join(' · '),
                    key: const Key('editTotal'),
                    style: theme.textTheme.titleMedium,
                  ),
                  ?_timeLine(context),
                  ..._gapLines(context),
                ],
              ),
            ),
            SizedBox(height: sizes.gapSmall),
            Expanded(
              child: ListView.builder(
                controller: _scroll,
                itemCount: pts.length,
                itemBuilder: _pointRow,
              ),
            ),
            if (pts.isNotEmpty && selected == null)
              Text(
                'Drag a point to move it. ${_tap(context)} it to delete.',
                style: theme.textTheme.bodySmall,
              ),
            SizedBox(height: sizes.gapSmall),
            _buttons(context),
          ],
        ),
      ),
    );
  }
}

/// A free (both axes) drag that claims the gesture after the same distance
/// as the map's own axis-wise recognisers. A stock [PanGestureRecognizer]
/// needs twice that and so always loses to the map pan. Set
/// [gestureSettings] from the [MediaQuery], as the map does: a phone's own
/// touch slop is shorter than [kTouchSlop].
class PointDragRecognizer extends PanGestureRecognizer {
  Offset? _down;
  Offset? _last;

  @override
  void addAllowedPointer(PointerDownEvent event) {
    _down = _last = event.position;
    super.addAllowedPointer(event);
  }

  @override
  void handleEvent(PointerEvent event) {
    _last = event.position;
    super.handleEvent(event);
  }

  @override
  bool hasSufficientGlobalDistanceToAccept(
    PointerDeviceKind pointerDeviceKind,
    double? deviceTouchSlop,
  ) {
    final d = _down, l = _last;
    return d != null &&
        l != null &&
        (l - d).distance > (deviceTouchSlop ?? kTouchSlop);
  }
}
