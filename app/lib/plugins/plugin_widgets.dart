// SPDX-License-Identifier: GPL-3.0-or-later

/// What the plugin screens share: a switch row, a notice box, a section
/// heading, and the plain words for a permission.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';

/// A permission in plain words, for the install screen and a plugin's page.
String permissionWords(PermissionDto p) => switch (p) {
  PermissionDto.position => 'Know where your boat is',
  PermissionDto.routesRead => 'Read your routes',
  PermissionDto.notices => 'Show notices',
  PermissionDto.propose =>
    'Suggest routes, marks and tracks (you approve them)',
  PermissionDto.files => 'Open files you pick',
  PermissionDto.network => 'Use the internet',
  PermissionDto.fieldsRead => "Read other plugins' data, like wind",
  PermissionDto.chartQuery => 'Check your chart for land and shallow water',
};

/// MiB with no decimals, for "64 MiB".
String mib(int bytes) => '${(bytes / (1024 * 1024)).ceil()} MiB';

/// A heading inside a plugin page.
class PluginHeading extends StatelessWidget {
  const PluginHeading(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Padding(
      padding: EdgeInsets.only(top: sizes.sectionGap, bottom: sizes.gap),
      child: Text(
        text,
        style: Theme.of(context).textTheme.titleLarge
            ?.copyWith(fontWeight: FontWeight.w800),
      ),
    );
  }
}

/// A row with a title, a detail line and a switch. The whole row is the tap
/// target. A null [onChanged] greys the row.
class PluginSwitchRow extends StatelessWidget {
  const PluginSwitchRow({
    super.key,
    required this.switchKey,
    required this.title,
    this.detail,
    required this.value,
    required this.onChanged,
    this.grey = false,
  });

  final Key switchKey;
  final String title;
  final String? detail;
  final bool value;
  final ValueChanged<bool>? onChanged;

  /// The title is greyed: the row can't be used now.
  final bool grey;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return InkWell(
      onTap: onChanged == null ? null : () => onChanged!(!value),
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
                    Text(
                      title,
                      style: sizes
                          .rowTitle(theme.textTheme)
                          ?.copyWith(
                            // Still red at night, only fainter.
                            color: grey
                                ? theme.colorScheme.onSurface.withValues(
                                    alpha: 0.6,
                                  )
                                : null,
                          ),
                    ),
                    if (detail != null)
                      Text(detail!, style: sizes.rowDetail(theme.textTheme)),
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
}

/// A boxed message (a warning, an error, a reason).
class PluginNotice extends StatelessWidget {
  const PluginNotice({super.key, required this.children});
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Container(
      margin: EdgeInsets.symmetric(vertical: sizes.gap),
      padding: EdgeInsets.all(sizes.noticePad),
      constraints: BoxConstraints(minHeight: sizes.noticeMin),
      decoration: BoxDecoration(
        border: Border.all(
          color: Theme.of(context).colorScheme.primary,
          width: sizes.noticeBorder,
        ),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: children,
      ),
    );
  }
}

/// A notice with one text.
Widget plainNotice(BuildContext context, String text, {Key? key}) {
  final sizes = DhruvaSizes.of(context);
  return PluginNotice(
    key: key,
    children: [Text(text, style: sizes.rowTitle(Theme.of(context).textTheme))],
  );
}

/// A permission with the plugin's own reason, as a list entry.
class PermissionEntry extends StatelessWidget {
  const PermissionEntry({super.key, required this.permission, this.reason});
  final PermissionDto permission;
  final String? reason;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            permissionWords(permission),
            style: sizes.rowTitle(theme.textTheme),
          ),
          if (reason != null && reason!.isNotEmpty)
            Text(reason!, style: sizes.rowDetail(theme.textTheme)),
        ],
      ),
    );
  }
}

/// A big button of a plugin page.
Widget pluginButton(
  BuildContext context, {
  required Key key,
  required String label,
  required VoidCallback? onPressed,
  bool filled = false,
}) {
  final h = DhruvaSizes.of(context).button;
  return SizedBox(
    height: h,
    child: filled
        ? FilledButton(key: key, onPressed: onPressed, child: Text(label))
        : OutlinedButton(key: key, onPressed: onPressed, child: Text(label)),
  );
}

/// What a plugin is doing, in words (spec §8.4). The engine's reason for a
/// turn-off reads "it crashed 3 times"; the sentence here drops the "it".
String stateText(PluginInfoDto p) {
  final reason = p.stateReason;
  return switch (p.state) {
    PluginStateDto.off => 'Off',
    PluginStateDto.starting => 'Starting',
    PluginStateDto.running => 'Running',
    PluginStateDto.stopped =>
      reason == null || reason.isEmpty ? 'Stopped' : 'Stopped: $reason',
    PluginStateDto.turnedOff =>
      reason == null || reason.isEmpty
          ? 'Turned off. Turn on again?'
          : 'Turned off: '
                '${reason.startsWith('it ') ? reason.substring(3) : reason}. '
                'Turn on again?',
  };
}
