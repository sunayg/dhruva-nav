// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// One entry of a folder's ⋯ menu.
class FolderAction {
  const FolderAction({
    required this.key,
    required this.label,
    required this.onSelected,
  });

  final Key key;
  final String label;
  final VoidCallback onSelected;
}

/// A folder on the Charts page that can only be imported or removed: its
/// name and a ⋯ with what can be done.
class ChartFolderRow extends StatelessWidget {
  const ChartFolderRow({
    super.key,
    required this.menuKey,
    required this.title,
    required this.actions,
    this.enabled = true,
  });

  /// The key of the ⋯ button.
  final Key menuKey;
  final String title;

  final List<FolderAction> actions;

  /// False while the charts are being read: the menu stays shut.
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return ConstrainedBox(
      constraints: BoxConstraints(minHeight: sizes.tile),
      child: Padding(
        padding: EdgeInsets.only(
          left: sizes.pagePad,
          right: sizes.gapSmall,
          top: sizes.gapSmall,
          bottom: sizes.gapSmall,
        ),
        child: Row(
          children: [
            Expanded(
              child: Text(title, style: sizes.rowTitle(theme.textTheme)),
            ),
            SizedBox(
              width: sizes.button,
              height: sizes.button,
              child: PopupMenuButton<FolderAction>(
                key: menuKey,
                tooltip: 'More',
                enabled: enabled,
                padding: EdgeInsets.zero,
                icon: const Icon(Icons.more_horiz),
                onSelected: (a) => a.onSelected(),
                itemBuilder: (_) => [
                  for (final a in actions)
                    PopupMenuItem<FolderAction>(
                      key: a.key,
                      value: a,
                      height: sizes.button,
                      child: Text(a.label),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
