// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/page_ink.dart';

/// A boxed message on a Settings page.
Widget settingsNotice(ThemeData theme, String text, {Key? key}) {
  final sizes = theme.extension<DhruvaSizes>() ?? DhruvaSizes.comfortable;
  return Container(
    key: key,
    margin: EdgeInsets.symmetric(vertical: sizes.gapSmall),
    padding: EdgeInsets.all(sizes.noticePad),
    decoration: BoxDecoration(
      border: Border.all(
        color: theme.colorScheme.primary,
        width: sizes.noticeBorder,
      ),
      borderRadius: BorderRadius.circular(sizes.noticeRadius),
    ),
    child: Text(text, style: sizes.rowDetail(theme.textTheme)),
  );
}

/// A row with a title, an optional line under it and a switch. It stands on
/// the page's margin.
Widget settingsSwitchRow(
  BuildContext context,
  ThemeData theme, {
  required Key switchKey,
  required String title,
  String? subtitle,
  required bool value,
  required ValueChanged<bool>? onChanged,
}) {
  final sizes = DhruvaSizes.of(context);
  return PageInk(
    reach: sizes.pagePad,
    onTap: onChanged == null ? null : () => onChanged(!value),
    child: ConstrainedBox(
      constraints: BoxConstraints(minHeight: sizes.tile),
      child: Row(
        children: [
          Expanded(
            child: Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(title, style: sizes.rowTitle(theme.textTheme)),
                  if (subtitle != null)
                    Text(subtitle, style: sizes.rowDetail(theme.textTheme)),
                ],
              ),
            ),
          ),
          SizedBox(width: sizes.gapLarge),
          Switch(key: switchKey, value: value, onChanged: onChanged),
        ],
      ),
    ),
  );
}

/// A button of the least button size.
Widget settingsSmallButton(
  BuildContext context, {
  required Key key,
  required String label,
  required VoidCallback? onPressed,
  bool filled = false,
}) {
  final size = DhruvaSizes.of(context);
  final style = ButtonStyle(
    minimumSize: WidgetStatePropertyAll(Size(size.button, size.button)),
  );
  return filled
      ? FilledButton(
          key: key,
          style: style,
          onPressed: onPressed,
          child: Text(label),
        )
      : OutlinedButton(
          key: key,
          style: style,
          onPressed: onPressed,
          child: Text(label),
        );
}

/// A button that opens a page.
Widget settingsPageButton(
  BuildContext context, {
  required Key key,
  required IconData icon,
  required String label,
  required VoidCallback onPressed,
}) => SizedBox(
  height: DhruvaSizes.of(context).button,
  child: OutlinedButton.icon(
    key: key,
    onPressed: onPressed,
    icon: Icon(icon),
    label: Text(label),
  ),
);

/// Ask first, with a Cancel and an OK. True only on OK.
Future<bool> settingsConfirm(
  BuildContext context, {
  required String title,
  required String body,
  required String okLabel,
  Key okKey = const Key('confirmOk'),
  String cancelLabel = 'Cancel',
  Key cancelKey = const Key('confirmCancel'),
}) async {
  final ok = await showClearDialog<bool>(
    context: context,
    builder: (dialog) => AlertDialog(
      // Large text on a small phone.
      scrollable: true,
      title: Text(title),
      content: Text(body),
      actions: [
        TextButton(
          key: cancelKey,
          style: TextButton.styleFrom(
            minimumSize: DhruvaSizes.of(dialog).dialogButton,
          ),
          onPressed: () => Navigator.of(dialog).pop(false),
          child: Text(cancelLabel),
        ),
        TextButton(
          key: okKey,
          style: TextButton.styleFrom(
            minimumSize: DhruvaSizes.of(dialog).dialogButton,
          ),
          onPressed: () => Navigator.of(dialog).pop(true),
          child: Text(okLabel),
        ),
      ],
    ),
  );
  return ok ?? false;
}

/// A row of a Settings list: the title, an optional grey line under it and
/// an arrow. Tapping it opens a page.
class SettingsRow extends StatelessWidget {
  const SettingsRow({
    super.key,
    required this.title,
    this.line,
    this.leading,
    required this.onTap,
  });

  final String title;

  /// The grey line under the title (any widget, so it can follow a value).
  final Widget? line;

  /// A sign before the title.
  final Widget? leading;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return InkWell(
      onTap: onTap,
      child: ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.tile),
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: sizes.pagePad,
            vertical: sizes.gapSmall,
          ),
          child: Row(
            children: [
              if (leading != null) ...[leading!, SizedBox(width: sizes.gap)],
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: sizes.rowTitle(theme.textTheme)),
                    if (line != null)
                      DefaultTextStyle(
                        style:
                            sizes.rowDetail(theme.textTheme) ??
                            const TextStyle(),
                        child: line!,
                      ),
                  ],
                ),
              ),
              const Icon(Icons.chevron_right),
            ],
          ),
        ),
      ),
    );
  }
}
