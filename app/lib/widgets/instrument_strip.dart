// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// Big numbers along the bottom of the chart: SOG and COG always, and
/// DTW / BTW / XTE while a route is followed.
class InstrumentStrip extends StatelessWidget {
  const InstrumentStrip({super.key, this.fix, this.follow});

  final PositionFixDto? fix;
  final FollowStatusDto? follow;

  /// Instrument numerals, in logical pixels (sp). Must stay >= 40.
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
    final f = follow;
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
      if (f != null && !f.finished) ...[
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
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          child: Wrap(
            alignment: WrapAlignment.spaceEvenly,
            spacing: 24,
            runSpacing: 4,
            children: cells,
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
    final small = TextStyle(
      color: color,
      fontSize: 18,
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
                fontSize: InstrumentStrip.numeralSize,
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
