// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// Shown on the chart while the main data file (marks, routes, tracks)
/// cannot be used. The chart, the anchor watch and MOB keep working; only
/// the data waits. The button appears only when the engine allows a new
/// file, and asks first.
class DataStoreStrip extends StatelessWidget {
  const DataStoreStrip({
    super.key,
    required this.error,
    required this.onStartNew,
  });

  final DataStoreErrorDto error;
  final VoidCallback onStartNew;

  static const buttonText = 'Start a new data file';
  static const confirmText =
      'Start a new data file? The old one is kept as a .bad copy.';

  Future<void> _ask(BuildContext context) async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        content: const Text(confirmText),
        actions: [
          TextButton(
            key: const Key('dataStoreCancel'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            key: const Key('dataStoreConfirm'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: const Text('Yes'),
          ),
        ],
      ),
    );
    if (ok ?? false) onStartNew();
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final short = isShortScreen(context);
    return Material(
      key: const Key('dataStoreStrip'),
      color: colors.bannerBackground,
      child: Container(
        width: double.infinity,
        constraints: BoxConstraints(minHeight: sizes.bannerMin),
        padding: EdgeInsets.symmetric(
          vertical: short ? sizes.gapSmall : sizes.gap,
          horizontal: sizes.gapLarge,
        ),
        decoration: BoxDecoration(
          border: Border(
            bottom: BorderSide(color: colors.bannerText, width: 3),
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              error.message,
              style: Theme.of(context).textTheme.titleMedium?.copyWith(
                color: colors.bannerText,
                fontWeight: FontWeight.w800,
              ),
            ),
            if (error.canStartNew) ...[
              SizedBox(height: sizes.gapSmall),
              OutlinedButton(
                key: const Key('dataStoreStartNew'),
                style: OutlinedButton.styleFrom(
                  foregroundColor: colors.bannerText,
                  side: BorderSide(color: colors.bannerText, width: 2),
                  minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                ),
                onPressed: () => _ask(context),
                child: const Text(buttonText),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
