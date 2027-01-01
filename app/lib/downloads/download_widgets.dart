// SPDX-License-Identifier: GPL-3.0-or-later

/// Small pieces shared by the Get charts and Download screens. Sizes come
/// from the theme; colours are the theme's, so Night has no white.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/dhruva_page.dart' show confirmDelete, errorText;

/// What to say for an error [e] from the chart server [who]: what a person
/// can do about it. The error's own text is the technical reason. [answered]
/// stands in where "[who] answered with an error" would not read well.
String serverErrorText(Object e, String who, {String? answered}) => switch (e) {
  BridgeError(kind: BridgeErrorKind.unreachable) =>
    "Can't reach $who. Check the internet and try again.",
  BridgeError(kind: BridgeErrorKind.serverError) =>
    answered ?? '$who answered with an error. Try again later.',
  BridgeError(kind: BridgeErrorKind.badArchive) =>
    "This download can't be used. Try again later.",
  _ => errorText(e),
};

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
        style: DhruvaSizes.of(context)
            .rowDetail(theme.textTheme)
            ?.copyWith(color: colour),
        child: child,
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
          Expanded(child: Text(label, style: sizes.rowDetail(theme.textTheme))),
          SizedBox(width: sizes.gap),
          Flexible(
            child: Text(
              value,
              key: valueKey,
              textAlign: TextAlign.end,
              style: sizes
                  .rowDetail(theme.textTheme)
                  ?.copyWith(fontWeight: FontWeight.w600),
            ),
          ),
        ],
      ),
    );
  }
}

/// A question with a "no" and a "yes"; true only for yes.
Future<bool> askYesNo(
  BuildContext context,
  String title,
  String body,
  (String, String) no,
  (String, String) yes,
) async {
  final answer = await showClearDialog<bool>(
    context: context,
    builder: (dialog) => AlertDialog(
      scrollable: true,
      title: Text(title),
      content: Text(body),
      actions: [
        for (final (value, (key, label)) in [(false, no), (true, yes)])
          TextButton(
            key: Key(key),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(value),
            child: Text(label),
          ),
      ],
    ),
  );
  return answer ?? false;
}

/// Before Cancel or Discard of [j]: with data on disk, ask. True to go on.
Future<bool> confirmDiscard(BuildContext context, DownloadJobDto j) async {
  if (j.doneBytes <= BigInt.zero) return true;
  return askYesNo(
    context,
    'Remove the download?',
    '${formatBytes(j.doneBytes.toInt())} so far is deleted.',
    ('keepButton', 'Keep'),
    ('discardConfirmButton', 'Remove'),
  );
}

/// A filled or outlined button at the theme's button height.
/// "Replace [folder]?" before a download replaces the charts in a folder.
/// True only if the user says yes.
Future<bool> confirmReplace(BuildContext context, String folder) =>
    confirmDelete(
      context,
      title: 'Replace $folder?',
      body: 'The old charts stay in use until the new ones are ready.',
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
