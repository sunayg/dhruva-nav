// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// Big numbers along the bottom of the chart: SOG and COG always, and
/// DTW / BTW / XTE while a route is followed. In Compact the user can fold
/// it to a thin bar; Comfortable always shows it.
class InstrumentStrip extends StatelessWidget {
  const InstrumentStrip({
    super.key,
    this.fix,
    this.follow,
    this.folded = false,
    this.onFoldChanged,
  });

  final PositionFixDto? fix;
  final FollowStatusDto? follow;

  /// Folded to a thin bar (Compact only), and the way to fold or unfold it.
  final bool folded;
  final ValueChanged<bool>? onFoldChanged;

  /// Instrument numerals in Comfortable, in logical pixels (sp). The
  /// numerals must stay >= 40 in every size (DhruvaSizes.numeral).
  static const numeralSize = 44.0;

  static String sog(double? kn) => kn == null ? '--.-' : kn.toStringAsFixed(1);

  static String bearing(double? deg) {
    if (deg == null) return '---°';
    final d = deg.round() % 360;
    return '${d.toString().padLeft(3, '0')}°';
  }

  static String distance(double nm) =>
      nm < 10 ? nm.toStringAsFixed(2) : nm.toStringAsFixed(1);

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final f = follow;
    final following = f != null && !f.finished;
    if (sizes.isCompact && folded) {
      return _FoldedBar(
        panel: colors.panel,
        following: following,
        onTap: () => onFoldChanged?.call(false),
      );
    }
    final cells = <Widget>[
      _Cell(
        label: 'SOG',
        value: sog(fix?.sogKn),
        unit: 'kn',
        valueKey: const Key('sogValue'),
      ),
      _Cell(
        label: 'COG',
        value: bearing(fix?.cogDeg),
        valueKey: const Key('cogValue'),
      ),
      if (following) ...[
        _Cell(label: 'DTW', value: distance(f.dtwNm), unit: 'nm'),
        _Cell(label: 'BTW', value: bearing(f.btwDeg)),
        _Cell(
          label: 'XTE',
          value: distance(f.xteNm.abs()),
          unit: f.xteNm >= 0 ? 'nm R' : 'nm L',
        ),
      ],
    ];
    return Material(
      color: colors.panel,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: 12,
            vertical: sizes.instrumentPadV,
          ),
          child: sizes.isCompact
              ? Row(
                  children: [
                    Expanded(child: _wrap(cells, sizes)),
                    IconButton(
                      key: const Key('instrumentsFoldButton'),
                      tooltip: 'Hide instruments',
                      constraints: BoxConstraints.tightFor(
                        width: sizes.button,
                        height: sizes.button,
                      ),
                      padding: EdgeInsets.zero,
                      onPressed: () => onFoldChanged?.call(true),
                      icon: const Icon(Icons.expand_more),
                    ),
                  ],
                )
              : _wrap(cells, sizes),
        ),
      ),
    );
  }
}

Widget _wrap(List<Widget> cells, DhruvaSizes sizes) => Wrap(
  alignment: WrapAlignment.spaceEvenly,
  spacing: sizes.instrumentSpacing,
  runSpacing: 4,
  children: cells,
);

/// The strip folded away: a thin bar that opens it again, saying so while
/// a route is followed, since its numbers are then hidden.
class _FoldedBar extends StatelessWidget {
  const _FoldedBar({
    required this.panel,
    required this.following,
    required this.onTap,
  });

  final Color panel;
  final bool following;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Material(
      color: panel,
      child: SafeArea(
        top: false,
        child: Tooltip(
          message: 'Show instruments',
          child: InkWell(
            key: const Key('instrumentsFolded'),
            onTap: onTap,
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: sizes.button),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  const Icon(Icons.expand_less),
                  if (following) ...[
                    const SizedBox(width: 8),
                    Text(
                      'Following route',
                      style: theme.textTheme.titleMedium?.copyWith(
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Cell extends StatelessWidget {
  const _Cell({
    required this.label,
    required this.value,
    this.unit,
    this.valueKey,
  });

  final String label;
  final String value;
  final String? unit;
  final Key? valueKey;

  @override
  Widget build(BuildContext context) {
    final color = Theme.of(context).colorScheme.onSurface;
    final sizes = DhruvaSizes.of(context);
    final small = TextStyle(
      color: color,
      fontSize: sizes.instrumentLabel,
      fontWeight: FontWeight.w600,
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: small),
        Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Text(
              value,
              key: valueKey,
              style: TextStyle(
                color: color,
                fontSize: sizes.numeral,
                fontWeight: FontWeight.bold,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
            if (unit != null) ...[
              const SizedBox(width: 4),
              Text(unit!, style: small),
            ],
          ],
        ),
      ],
    );
  }
}
