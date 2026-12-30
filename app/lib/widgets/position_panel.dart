// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'bearing_text.dart';
import 'position_text.dart';

/// The boat's position with the magnetic variation there and the model it
/// comes from. Shown in a sheet when the position cell is tapped.
class PositionPanel extends StatelessWidget {
  const PositionPanel({
    super.key,
    required this.fix,
    required this.var_,
    this.model,
    this.old = false,
  });

  /// The position is no longer current: say when it was.
  final bool old;

  final PositionFixDto fix;

  /// Named `var_` because `var` is a Dart keyword.
  final VariationDto var_;

  /// For the dates in the out-of-date note, when known.
  final ModelInfoDto? model;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.primary;
    final note = magneticNote(var_, model: model);
    final big = sizes.rowTitle(theme.textTheme);
    final detail = sizes.rowDetail(theme.textTheme);
    return Padding(
      key: const Key('positionPanel'),
      padding: EdgeInsets.symmetric(
        horizontal: sizes.gapLarge,
        vertical: sizes.gap,
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (old)
            Text(
              'Last position, ${formatFixTime(fix.timeMs)}',
              style: big?.copyWith(color: warning),
            ),
          Text(formatLat(fix.pos.lat), style: big),
          Text(formatLon(fix.pos.lon), style: big),
          SizedBox(height: sizes.gap),
          Text('Var ${formatVariation(var_.varDeg)}', style: big),
          Text(var_.manual ? 'Manual' : var_.modelName, style: detail),
          if (note != null)
            Padding(
              padding: EdgeInsets.only(top: sizes.gap),
              child: Text(
                note,
                key: const Key('positionPanelNote'),
                style: detail?.copyWith(color: warning),
              ),
            ),
        ],
      ),
    );
  }
}
