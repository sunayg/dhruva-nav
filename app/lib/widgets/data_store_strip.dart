// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'clear_dialog.dart';
import 'quiet_row.dart' show MainButton;

/// Shown on the chart while the main data file (marks, routes, tracks)
/// cannot be used. The chart, the anchor watch and MOB keep working; only
/// the data waits. The words are picked by the engine's cause, never read
/// from its message: that one is for Details. "Start new" appears only
/// when the engine allows a new file, and asks first.
class DataStoreStrip extends StatelessWidget {
  const DataStoreStrip({
    super.key,
    required this.error,
    required this.onStartNew,
    this.dialogContext,
  });

  final DataStoreErrorDto error;
  final VoidCallback onStartNew;

  /// Where the dialogs open from (one below the app's Navigator); the
  /// strip's own context when null. The copy above a page sits over the
  /// Navigator, so it asks the chart's (#124).
  final BuildContext Function()? dialogContext;

  static const headline = "Your marks, routes and tracks can't be opened";
  static const openingText = 'Opening your marks, routes and tracks';
  static const damagedText = 'Their file is damaged.';
  static const inUseText =
      'Another program is using them. They come back once it is done.';
  static const otherText = 'Dhruva may need a restart or an update.';
  static const startNewText = 'Start new';
  static const questionTitle = 'Start a new file?';

  bool get _opening => error.cause == DataStoreCauseDto.opening;

  String? get _second => switch (error.cause) {
    DataStoreCauseDto.opening => null,
    DataStoreCauseDto.damaged => damagedText,
    DataStoreCauseDto.inUse => inUseText,
    DataStoreCauseDto.other => otherText,
  };

  /// With no question to hold the Details, a tap on the strip shows them.
  bool get _tapForDetails => !error.canStartNew && !_opening;

  Future<void> _ask(BuildContext context) async {
    final ok = await showClearDialog<bool>(
      context: dialogContext?.call() ?? context,
      builder: (dialog) {
        final sizes = DhruvaSizes.of(dialog);
        final text = Theme.of(dialog).textTheme;
        Widget fact(String name, String what) => Padding(
          padding: EdgeInsets.only(top: sizes.gapSmall),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(name, style: text.titleSmall),
              Text(what),
            ],
          ),
        );
        return AlertDialog(
          scrollable: true,
          // Close-set: beside MOB a phone leaves the dialog half a screen.
          titlePadding: EdgeInsets.fromLTRB(
            sizes.gapLarge,
            sizes.gapLarge,
            sizes.gapLarge,
            0,
          ),
          contentPadding: EdgeInsets.fromLTRB(
            sizes.gapLarge,
            sizes.gapSmall,
            sizes.gapLarge,
            0,
          ),
          actionsPadding: EdgeInsets.all(sizes.gapSmall),
          title: const Text(questionTitle),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                "Your old marks, routes and tracks won't come back.",
                style: text.bodyMedium?.copyWith(fontWeight: FontWeight.w800),
              ),
              SizedBox(height: sizes.gapSmall),
              const Text(
                "The damaged file stays on this device, but Dhruva can't "
                'read it.',
              ),
              fact(
                'Reset',
                'Marks, routes, tracks, chart groups, added chart folders '
                    'and depth settings',
              ),
              fact('Stays', 'Your charts, anchor watch and man overboard'),
              SizedBox(height: sizes.gapSmall),
              const Text(
                'If you exported your marks before, you can import that file '
                'next.',
              ),
              ExpansionTile(
                key: const Key('dataStoreDetailsFold'),
                title: const Text('Details'),
                minTileHeight: sizes.button,
                tilePadding: EdgeInsets.zero,
                shape: const Border(),
                collapsedShape: const Border(),
                expandedCrossAxisAlignment: CrossAxisAlignment.start,
                children: [Text(error.message)],
              ),
            ],
          ),
          actions: [
            TextButton(
              key: const Key('dataStoreCancel'),
              style: TextButton.styleFrom(minimumSize: sizes.dialogButton),
              onPressed: () => Navigator.of(dialog).pop(false),
              child: const Text('Not now'),
            ),
            MainButton(
              key: const Key('dataStoreConfirm'),
              minimumSize: sizes.dialogButton,
              onPressed: () => Navigator.of(dialog).pop(true),
              label: const Text(startNewText),
            ),
          ],
        );
      },
    );
    if (ok ?? false) onStartNew();
  }

  Future<void> _showDetails(BuildContext context) => showClearDialog<void>(
    context: dialogContext?.call() ?? context,
    builder: (dialog) => AlertDialog(
      key: const Key('dataStoreDetails'),
      scrollable: true,
      title: const Text('Details'),
      content: Text(error.message),
      actions: [
        TextButton(
          key: const Key('dataStoreDetailsClose'),
          style: TextButton.styleFrom(
            minimumSize: DhruvaSizes.of(dialog).dialogButton,
          ),
          onPressed: () => Navigator.of(dialog).pop(),
          child: const Text('Close'),
        ),
      ],
    ),
  );

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final short = isShortScreen(context);
    // The side column is narrow: the button goes under the words there.
    // No LayoutBuilder: that column measures its strips by their intrinsic
    // height.
    final beside = stripsBeside(context);
    final icon = Icon(Icons.warning_amber, color: colors.bannerText);
    final body = Row(
      children: [
        icon,
        SizedBox(width: sizes.gap),
        Expanded(
          child: beside
              ? Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _words(context, colors, short),
                    if (error.canStartNew) ...[
                      SizedBox(height: sizes.gapSmall),
                      _button(context, colors, sizes),
                    ],
                  ],
                )
              : _words(context, colors, short),
        ),
        if (error.canStartNew && !beside) ...[
          SizedBox(width: sizes.gap),
          _button(context, colors, sizes),
        ],
        // Says that the strip can be tapped.
        if (_tapForDetails) ...[
          SizedBox(width: sizes.gap),
          Icon(Icons.info_outline, color: colors.bannerText),
        ],
      ],
    );
    final box = Container(
      width: double.infinity,
      constraints: BoxConstraints(minHeight: sizes.bannerMin),
      padding: EdgeInsets.symmetric(
        vertical: short ? 2 : sizes.gapSmall,
        horizontal: sizes.gapLarge,
      ),
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: colors.bannerText, width: 3)),
      ),
      child: body,
    );
    return Material(
      key: const Key('dataStoreStrip'),
      color: colors.bannerBackground,
      child: _tapForDetails
          ? InkWell(onTap: () => _showDetails(context), child: box)
          : box,
    );
  }

  Widget _words(BuildContext context, DhruvaColors colors, bool short) {
    final text = Theme.of(context).textTheme;
    final first = short ? text.bodyMedium : text.titleMedium;
    final second = _second;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          _opening ? openingText : headline,
          style: first?.copyWith(
            color: colors.bannerText,
            fontWeight: FontWeight.w800,
          ),
        ),
        if (second != null)
          Text(
            second,
            style: text.bodyMedium?.copyWith(color: colors.bannerText),
          ),
      ],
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
      child: const Text(startNewText),
    );
  }
}
