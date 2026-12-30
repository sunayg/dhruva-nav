// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'clear_dialog.dart';

/// Shown on the chart while the main data file (marks, routes, tracks)
/// cannot be used. The chart, the anchor watch and MOB keep working; only
/// the data waits. The button appears only when the engine allows a new
/// file, and asks first.
class DataStoreStrip extends StatelessWidget {
  const DataStoreStrip({
    super.key,
    required this.error,
    required this.onStartNew,
    this.dialogContext,
  });

  final DataStoreErrorDto error;
  final VoidCallback onStartNew;

  /// Where the confirm dialog opens from (one below the app's Navigator);
  /// the strip's own context when null. The copy above a page sits over
  /// the Navigator, so it asks the chart's (#124).
  final BuildContext Function()? dialogContext;

  static const buttonText = 'Start a new data file';
  static const confirmText =
      'Start a new data file? The old one is kept as a .bad copy.';

  Future<void> _ask(BuildContext context) async {
    final ok = await showClearDialog<bool>(
      context: dialogContext?.call() ?? context,
      builder: (dialog) => AlertDialog(
        scrollable: true,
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
    final wide = MediaQuery.sizeOf(context).width >= 560;
    return Material(
      key: const Key('dataStoreStrip'),
      color: colors.bannerBackground,
      child: Container(
        width: double.infinity,
        constraints: BoxConstraints(minHeight: sizes.bannerMin),
        padding: EdgeInsets.symmetric(
          vertical: short ? 2 : sizes.gap,
          horizontal: sizes.gapLarge,
        ),
        decoration: BoxDecoration(
          border: Border(
            bottom: BorderSide(color: colors.bannerText, width: 3),
          ),
        ),
        // No LayoutBuilder: the side column measures its strips by their
        // intrinsic height. In that column the strip is narrow, so it is
        // always the column layout there.
        child: short && !stripsBeside(context) && wide
            ? _row(context, colors, sizes)
            : _column(context, colors, sizes, short),
      ),
    );
  }

  Widget _message(BuildContext context, DhruvaColors colors, bool short) {
    final style = short
        ? Theme.of(context).textTheme.bodyMedium
        : Theme.of(context).textTheme.titleMedium;
    return Text(
      error.message,
      style: style?.copyWith(
        color: colors.bannerText,
        fontWeight: FontWeight.w800,
      ),
    );
  }

  Widget _button(BuildContext context, DhruvaColors colors, DhruvaSizes sizes) {
    return OutlinedButton(
      key: const Key('dataStoreStartNew'),
      style: OutlinedButton.styleFrom(
        foregroundColor: colors.bannerText,
        side: BorderSide(color: colors.bannerText, width: 2),
        minimumSize: Size(sizes.buttonMinWidth, sizes.button),
      ),
      onPressed: () => _ask(context),
      child: const Text(buttonText),
    );
  }

  /// Message, then the button under it.
  Widget _column(
    BuildContext context,
    DhruvaColors colors,
    DhruvaSizes sizes,
    bool short,
  ) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        _message(context, colors, short),
        if (error.canStartNew) ...[
          SizedBox(height: sizes.gapSmall),
          _button(context, colors, sizes),
        ],
      ],
    );
  }

  /// Short and wide screens: one row, so the strip takes the least height.
  Widget _row(BuildContext context, DhruvaColors colors, DhruvaSizes sizes) {
    return Row(
      children: [
        Expanded(child: _message(context, colors, true)),
        if (error.canStartNew) ...[
          SizedBox(width: sizes.gap),
          _button(context, colors, sizes),
        ],
      ],
    );
  }
}
