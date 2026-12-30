// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/instrument_strip.dart';
import '../widgets/quiet_row.dart' show MainButton;

/// Under the chart on a phone while a route is shown: its name, length and
/// points, Close and Follow.
class ShownRouteBar extends StatelessWidget {
  const ShownRouteBar({
    super.key,
    required this.route,
    required this.lengthNm,
    required this.onClose,
    required this.onFollow,
  });

  final RouteDto route;
  final double lengthNm;
  final VoidCallback onClose;
  final VoidCallback onFollow;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final n = route.points.length;
    return Material(
      key: const Key('shownRouteBar'),
      color: Theme.of(context).scaffoldBackgroundColor,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // A long name or large text scrolls here rather than squeeze
              // the chart.
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxHeight: math.max(
                    MediaQuery.sizeOf(context).height *
                        sizes.editTextMaxScreenFraction,
                    sizes.tapFloor,
                  ),
                ),
                child: SingleChildScrollView(
                  primary: false,
                  // Side by side when they fit.
                  child: Wrap(
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: sizes.gap,
                    children: [
                      Text(route.name, style: text.titleLarge),
                      Text(
                        '${InstrumentStrip.distance(lengthNm)} nm · '
                        '${n == 1 ? '1 point' : '$n points'}',
                        style: text.bodyMedium,
                      ),
                    ],
                  ),
                ),
              ),
              SizedBox(height: sizes.gapSmall),
              Row(
                children: [
                  OutlinedButton(
                    key: const Key('shownRouteClose'),
                    style: OutlinedButton.styleFrom(
                      minimumSize: Size(sizes.editCancelWidth, sizes.button),
                    ),
                    onPressed: onClose,
                    child: const Text('Close'),
                  ),
                  SizedBox(width: sizes.gapSmall),
                  Expanded(
                    child: MainButton(
                      key: const Key('shownRouteFollow'),
                      minimumSize: Size(sizes.tapFloor, sizes.button),
                      onPressed: onFollow,
                      label: const FittedBox(
                        fit: BoxFit.scaleDown,
                        child: Text('Follow'),
                      ),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}
