// SPDX-License-Identifier: GPL-3.0-or-later

/// The drafts strip: the engine's sentence about the newest draft and a
/// chevron. It sits under every safety strip and the SIMULATOR banner. A draft is only a
/// proposal; nothing happens until a person saves it in the sheet.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

class DraftsStrip extends StatelessWidget {
  const DraftsStrip({
    super.key,
    required this.draft,
    required this.more,
    required this.onShow,
  });

  /// The newest draft.
  final DraftDto draft;

  /// How many older drafts wait behind it.
  final int more;
  final VoidCallback onShow;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    return Material(
      key: const Key('draftsStrip'),
      color: scheme.surface,
      child: InkWell(
        onTap: onShow,
        child: Container(
          constraints: BoxConstraints(minHeight: sizes.draftStripMin),
          padding: EdgeInsets.symmetric(
            horizontal: sizes.noticePad,
            vertical: sizes.gapSmall,
          ),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
          ),
          child: Row(
            children: [
              Icon(Icons.auto_awesome, color: scheme.primary),
              SizedBox(width: sizes.gap),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      draft.summary,
                      maxLines: 3,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.titleMedium?.copyWith(
                        color: scheme.primary,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                    if (more > 0)
                      Text(
                        'and $more more',
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: scheme.onSurfaceVariant,
                        ),
                      ),
                  ],
                ),
              ),
              SizedBox(width: sizes.gap),
              Icon(
                Icons.chevron_right,
                size: sizes.icon,
                color: scheme.primary,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
