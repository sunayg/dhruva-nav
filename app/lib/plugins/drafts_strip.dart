// SPDX-License-Identifier: GPL-3.0-or-later

/// The drafts strip: "`Who` proposes: `summary` · Show", and under it the
/// engine's warning, if it has one. It sits under every safety strip and the
/// SIMULATOR banner. A draft is only a proposal; nothing happens until a
/// person approves it in the sheet.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// Who proposes a draft, as shown. An AI app is always called one, so an app
/// named like a plugin can't pass for it.
extension DraftProposer on DraftDto {
  String get proposer => fromAi ? 'AI app “$sourceName”' : sourceName;
}

/// A line that must be seen before Approve: bold, in the warning colour,
/// with an icon. It wraps and is never cut.
class DraftWarning extends StatelessWidget {
  const DraftWarning(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colour = theme.extension<DhruvaColors>()!.warning;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Icon(Icons.warning_amber, color: colour),
        SizedBox(width: DhruvaSizes.of(context).gapSmall),
        Expanded(
          child: Text(
            text,
            style: theme.textTheme.titleMedium?.copyWith(
              color: colour,
              fontWeight: FontWeight.w800,
            ),
          ),
        ),
      ],
    );
  }
}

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
    // A download's line is the plugin's: what will be fetched, and from
    // where. It is never cut.
    final whole = draft.kind == DraftKindDto.pluginRun;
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
                      '${draft.proposer} proposes: ${draft.summary} · Show',
                      maxLines: whole ? null : 3,
                      overflow: whole ? null : TextOverflow.ellipsis,
                      style: theme.textTheme.titleMedium?.copyWith(
                        color: scheme.primary,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                    if (draft.warning case final w?) DraftWarning(w),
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
            ],
          ),
        ),
      ),
    );
  }
}
