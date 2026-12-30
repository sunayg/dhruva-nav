// SPDX-License-Identifier: GPL-3.0-or-later

/// The sign at the top left of the chart that a track is recording.
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// A red dot and "Recording"; a tap opens Tracks.
class RecordingChip extends StatelessWidget {
  const RecordingChip({super.key, required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final shape = StadiumBorder(
      side: BorderSide(
        color: theme.colorScheme.outline,
        width: sizes.noteBorder,
      ),
    );
    return Material(
      color: colors.panel,
      shape: shape,
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: sizes.button,
            minWidth: sizes.tapFloor,
          ),
          child: Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.gap),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: sizes.gapSmall * 1.5,
                  height: sizes.gapSmall * 1.5,
                  decoration: BoxDecoration(
                    color: colors.mob,
                    shape: BoxShape.circle,
                  ),
                ),
                SizedBox(width: sizes.gapSmall),
                Flexible(
                  child: Text(
                    'Recording',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleSmall?.copyWith(
                      color: theme.colorScheme.onSurface,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
