// SPDX-License-Identifier: GPL-3.0-or-later

/// Placing a MOB mark by hand: the panel under the chart, in the place of
/// the instrument strip. It is never on the chart, so it covers neither the
/// cross nor the red button.
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

class PlaceMarkPanel extends StatelessWidget {
  const PlaceMarkPanel({
    super.key,
    required this.onPlace,
    required this.onCancel,
  });

  final VoidCallback onPlace;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final size = Size(sizes.buttonMinWidth, sizes.bigButton);
    return Material(
      key: const Key('pickBar'),
      color: theme.scaffoldBackgroundColor,
      shape: Border(
        top: BorderSide(
          color: theme.colorScheme.onSurface,
          width: sizes.noteBorder,
        ),
      ),
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Where the room is short, only the words give way.
              // With very big text they scroll, to leave the strips room.
              Flexible(
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    maxHeight: MediaQuery.sizeOf(context).height / 4,
                  ),
                  child: SingleChildScrollView(
                    child: Text(
                      'Drag the chart until the cross is where they went in.',
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                ),
              ),
              SizedBox(height: sizes.gapSmall),
              Row(
                children: [
                  Expanded(
                    child: OutlinedButton(
                      key: const Key('pickCancelButton'),
                      style: OutlinedButton.styleFrom(
                        minimumSize: size,
                        visualDensity: VisualDensity.standard,
                      ),
                      onPressed: onCancel,
                      child: const Text('Cancel'),
                    ),
                  ),
                  SizedBox(width: sizes.gap),
                  Expanded(
                    child: FilledButton(
                      key: const Key('pickPlaceButton'),
                      style: FilledButton.styleFrom(
                        minimumSize: size,
                        visualDensity: VisualDensity.standard,
                      ),
                      onPressed: onPlace,
                      child: const Text('Place'),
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
