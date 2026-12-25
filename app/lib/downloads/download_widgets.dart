// SPDX-License-Identifier: GPL-3.0-or-later

/// Small pieces shared by the Get charts and Download screens. Sizes come
/// from the theme; colours are the theme's, so Night has no white.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show confirmDelete;

/// A small label: the source, "Not official", "Planning only".
class ChartChip extends StatelessWidget {
  const ChartChip(this.text, {super.key, this.caution = false});

  final String text;

  /// Drawn in the caution colour (not official, planning only).
  final bool caution;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colour = caution
        ? (theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error)
        : theme.colorScheme.primary;
    return Container(
      padding: EdgeInsets.symmetric(
        horizontal: sizes.gapSmall,
        vertical: sizes.shortGap,
      ),
      decoration: BoxDecoration(
        border: Border.all(color: colour),
        borderRadius: BorderRadius.circular(sizes.shortPad),
      ),
      child: Text(
        text,
        style: theme.textTheme.labelMedium?.copyWith(color: colour),
      ),
    );
  }
}

/// A boxed caution or notice: the warning colour round the text.
class Notice extends StatelessWidget {
  const Notice({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colour =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.primary;
    return Container(
      margin: EdgeInsets.symmetric(vertical: sizes.gapSmall),
      padding: EdgeInsets.all(sizes.noticePad),
      decoration: BoxDecoration(
        border: Border.all(color: colour, width: sizes.noticeBorder),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      child: DefaultTextStyle.merge(
        style: theme.textTheme.bodyLarge?.copyWith(color: colour),
        child: child,
      ),
    );
  }
}

/// A row of choices as one control: the chosen one filled.
class Segments<T> extends StatelessWidget {
  const Segments({
    super.key,
    required this.value,
    required this.choices,
    required this.onChanged,
  });

  final T value;

  /// Each choice: its value, key name and label.
  final List<(T, String, String)> choices;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final scheme = theme.colorScheme;
    return Container(
      decoration: BoxDecoration(
        border: Border.all(color: scheme.primary, width: sizes.noteBorder),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      clipBehavior: Clip.antiAlias,
      child: Row(
        children: [
          for (final (v, name, label) in choices)
            Expanded(
              child: Material(
                key: Key(name),
                color: v == value ? scheme.primary : scheme.surface,
                child: InkWell(
                  onTap: () => onChanged(v),
                  child: ConstrainedBox(
                    constraints: BoxConstraints(minHeight: sizes.button),
                    child: Center(
                      child: Padding(
                        padding: EdgeInsets.symmetric(
                          horizontal: sizes.gapSmall,
                        ),
                        child: Text(
                          label,
                          textAlign: TextAlign.center,
                          style: theme.textTheme.titleMedium?.copyWith(
                            color: v == value
                                ? scheme.onPrimary
                                : scheme.primary,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// A label with its value on the right.
class KvRow extends StatelessWidget {
  const KvRow(this.label, this.value, {super.key, this.valueKey});

  final String label;
  final String value;
  final Key? valueKey;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.rowPadV),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(child: Text(label, style: theme.textTheme.bodyLarge)),
          SizedBox(width: sizes.gap),
          Flexible(
            child: Text(
              value,
              key: valueKey,
              textAlign: TextAlign.end,
              style: theme.textTheme.titleMedium,
            ),
          ),
        ],
      ),
    );
  }
}

/// A filled or outlined button at the theme's button height.
/// "Replace [folder]?" before a download replaces the charts in a folder.
/// True only if the user says yes.
Future<bool> confirmReplace(BuildContext context, String folder) =>
    confirmDelete(
      context,
      title: 'Replace $folder?',
      body:
          'The charts in $folder are replaced when the new ones are '
          'ready. Until then they stay in use.',
      confirmLabel: 'Replace',
    );

/// Whether [e] is the engine asking for a yes to "Replace?".
bool needsReplace(Object e) =>
    e is BridgeError && e.kind == BridgeErrorKind.replaceNeeded;

Widget downloadButton(
  BuildContext context, {
  required Key key,
  required String label,
  required VoidCallback? onPressed,
  bool filled = true,
}) {
  final sizes = DhruvaSizes.of(context);
  final style = ButtonStyle(
    minimumSize: WidgetStatePropertyAll(
      Size(sizes.buttonMinWidth, sizes.button),
    ),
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
