// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_page.dart';

/// The followed route, with the instruments: its name and next point (a tap
/// opens it in Routes) and Stop. It needs no position.
class FollowLine extends StatelessWidget {
  const FollowLine({
    required this.name,
    required this.next,
    required this.count,
    required this.onOpen,
    required this.onStop,
  }) : super(key: const Key('followLine'));

  final String name;

  /// The next point, from 0; null if the engine gives none.
  final int? next;
  final int count;
  final VoidCallback onOpen;
  final VoidCallback onStop;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final next = this.next;
    return Row(
      children: [
        Expanded(
          child: InkWell(
            key: const Key('followLineOpen'),
            onTap: onOpen,
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: sizes.button),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          name,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: theme.textTheme.titleMedium?.copyWith(
                            color: theme.colorScheme.onSurface,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        if (next != null && next < count)
                          Text(
                            'To point ${next + 1} of $count',
                            style: sizes
                                .rowDetail(theme.textTheme)
                                ?.copyWith(
                                  color: theme.colorScheme.onSurfaceVariant,
                                ),
                          ),
                      ],
                    ),
                  ),
                  Icon(
                    Icons.chevron_right,
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ],
              ),
            ),
          ),
        ),
        SizedBox(width: sizes.gap),
        OutlinedButton(
          key: const Key('followStop'),
          style: OutlinedButton.styleFrom(
            minimumSize: Size(sizes.buttonMinWidth, sizes.button),
          ),
          onPressed: onStop,
          child: const Text('Stop'),
        ),
      ],
    );
  }
}

/// "Stop following?", asked from the line and from Routes. With [changes]
/// and [still] the question goes by itself once the route is no longer the
/// followed one.
Future<bool> confirmStopFollowing(
  BuildContext context,
  String name, {
  Listenable? changes,
  bool Function()? still,
}) => confirmDelete(
  context,
  title: 'Stop following?',
  body: '$name stays in your routes.',
  cancelLabel: 'Keep',
  confirmLabel: 'Stop',
  changes: changes,
  still: still,
);
