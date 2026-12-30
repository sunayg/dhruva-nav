// SPDX-License-Identifier: GPL-3.0-or-later

/// The credit line of downloaded packs: CC BY-SA and ODbL charts need
/// their credit shown while they are on screen. Worked out from data the
/// chart screen already has (the installed packs and the chart list, read
/// at start and when the charts change), so a map move costs no engine
/// call.
library;

import 'dart:async';

import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../widgets/app_text.dart';
import '../theme.dart';

/// The credit About shows when no installed pack has one.
const defaultMapCredit = '© OpenStreetMap contributors, © OpenSeaMap';

/// The charts of each downloaded pack that has a credit, by their boxes.
class PackCredits {
  const PackCredits._(this._packs);

  /// The credit of each of [installed] that has one, once each, in order.
  /// For About: no map view, no chart boxes.
  static List<String> listOf(List<InstalledPackDto> installed) {
    final out = <String>[];
    for (final p in installed) {
      final credit = p.attribution?.trim();
      if (credit == null || credit.isEmpty || out.contains(credit)) continue;
      out.add(credit);
    }
    return out;
  }

  static const empty = PackCredits._([]);

  /// Each pack's credit, the box round all its charts and each chart box
  /// as (south, west, north, east).
  final List<_PackBoxes> _packs;

  /// The packs of [installed] with a credit, and their charts in [charts]
  /// (the charts below each pack's folder).
  factory PackCredits.of(
    List<InstalledPackDto> installed,
    List<ChartInfoDto> charts,
  ) {
    final packs = <_PackBoxes>[];
    for (final p in installed) {
      final credit = p.attribution;
      if (credit == null || credit.trim().isEmpty) continue;
      final folder = p.folder.endsWith('/') ? p.folder : '${p.folder}/';
      final boxes = <(double, double, double, double)>[];
      for (final c in charts) {
        if (c.path.startsWith(folder)) {
          boxes.add((c.south, c.west, c.north, c.east));
        }
      }
      if (boxes.isNotEmpty) packs.add(_PackBoxes(credit.trim(), boxes));
    }
    return PackCredits._(packs);
  }

  /// The credits of the packs with a chart in [view], once each and joined
  /// with " · ", then "Not for primary navigation"; null when none.
  String? at(LatLngBounds view) {
    final credits = <String>[];
    for (final p in _packs) {
      if (credits.contains(p.credit)) continue;
      if (p.boxes.any((b) => _overlaps(b, view))) credits.add(p.credit);
    }
    if (credits.isEmpty) return null;
    return [...credits, notForNavigation].join(' · ');
  }

  /// A chart box (west > east crosses 180) against a view. flutter_map
  /// cuts a view at ±180, so the view never crosses it.
  static bool _overlaps((double, double, double, double) b, LatLngBounds v) {
    final (south, west, north, east) = b;
    if (north < v.south || south > v.north) return false;
    bool hits(double w, double e) => e >= v.west && w <= v.east;
    return west <= east
        ? hits(west, east)
        : hits(west, 180) || hits(-180, east);
  }
}

class _PackBoxes {
  const _PackBoxes(this.credit, this.boxes);

  final String credit;
  final List<(double, double, double, double)> boxes;
}

/// The small line at the chart's bottom left. Taps go through it.
class CreditLine extends StatelessWidget {
  const CreditLine({super.key, required this.text});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return IgnorePointer(
      child: DecoratedBox(
        key: const Key('creditLine'),
        decoration: BoxDecoration(
          color: theme.scaffoldBackgroundColor.withValues(alpha: 0.85),
          borderRadius: BorderRadius.circular(sizes.shortPad),
        ),
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: sizes.gapSmall,
            vertical: sizes.shortGap,
          ),
          child: Text(
            text,
            style: theme.textTheme.labelSmall?.copyWith(
              color: theme.colorScheme.onSurface,
            ),
          ),
        ),
      ),
    );
  }
}

/// The credit on a phone, or beside a folded sidebar: shown at first and
/// whenever [text] changes, gone after 5 s or at the first [mapMoved] (a
/// pan or zoom by the user). The (i) stays in the corner and shows it again.
/// Nothing at all while [text] is null.
class FadingCredit extends StatefulWidget {
  const FadingCredit({
    super.key,
    required this.text,
    required this.mapMoved,
    this.beside,
  });

  /// Something whose row the (i) shares; the line then shows over that row,
  /// so nothing under it moves as the line comes and goes.
  final Widget? beside;

  final String? text;
  final Stream<void> mapMoved;

  static const shownFor = Duration(seconds: 5);

  @override
  State<FadingCredit> createState() => _FadingCreditState();
}

class _FadingCreditState extends State<FadingCredit> {
  bool _shown = true;
  Timer? _timer;
  StreamSubscription<void>? _moves;

  @override
  void initState() {
    super.initState();
    _listen();
    _show();
  }

  @override
  void didUpdateWidget(FadingCredit old) {
    super.didUpdateWidget(old);
    if (old.mapMoved != widget.mapMoved) _listen();
    if (old.text != widget.text) _show();
  }

  void _listen() {
    _moves?.cancel();
    _moves = widget.mapMoved.listen((_) => _hide());
  }

  void _show() {
    _timer?.cancel();
    _timer = widget.text == null ? null : Timer(FadingCredit.shownFor, _hide);
    _shown = true;
  }

  void _hide() {
    _timer?.cancel();
    _timer = null;
    if (mounted && _shown) setState(() => _shown = false);
  }

  @override
  void dispose() {
    _timer?.cancel();
    _moves?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final text = widget.text;
    final beside = widget.beside;
    if (text == null) return beside ?? const SizedBox.shrink();
    final sizes = DhruvaSizes.of(context);
    final info = IconButton(
      key: const Key('creditInfo'),
      onPressed: () => setState(_show),
      constraints: BoxConstraints.tightFor(
        width: sizes.tapFloor,
        height: sizes.tapFloor,
      ),
      padding: EdgeInsets.zero,
      color: Theme.of(context).colorScheme.onSurface,
      icon: const Icon(Icons.info_outline),
    );
    final line = AnimatedSwitcher(
      duration: const Duration(milliseconds: 300),
      child: _shown
          ? CreditLine(text: text)
          : const SizedBox.shrink(key: Key('creditHidden')),
    );
    if (beside == null) {
      return Row(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          info,
          Flexible(child: line),
        ],
      );
    }
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        line,
        Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            Flexible(child: beside),
            SizedBox(width: sizes.gapSmall),
            info,
          ],
        ),
      ],
    );
  }
}
