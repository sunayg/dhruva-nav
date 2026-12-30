// SPDX-License-Identifier: GPL-3.0-or-later

/// The sign at the top left of the chart that a track is recording.
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// What the recording is doing.
enum RecordingState { recording, noGps, poorGps }

/// The one rule, for the chip and the Tracks page. [noPosition]: there is no
/// current position. [paused]: the engine has had no fix that it could
/// record for a while.
RecordingState recordingState({
  required bool noPosition,
  required bool paused,
}) => noPosition
    ? RecordingState.noGps
    : paused
    ? RecordingState.poorGps
    : RecordingState.recording;

String recordingText(RecordingState state) => switch (state) {
  RecordingState.recording => 'Recording',
  RecordingState.noGps => 'Recording paused, no GPS',
  RecordingState.poorGps => 'Recording paused, poor GPS',
};

enum _Look { beside, close, under, markOnly }

/// A red dot and "Recording"; paused, a grey ring (red in Night) and why.
/// A tap opens Tracks. Long words wrap to another line, whole. On a chart
/// too narrow or too low for them, only the dot or ring is drawn and the
/// words are kept for a screen reader.
class RecordingChip extends StatelessWidget {
  const RecordingChip({
    super.key,
    required this.onTap,
    this.state = RecordingState.recording,
    this.maxHeight = double.infinity,
  });

  final VoidCallback onTap;
  final RecordingState state;

  /// The room there is for the chip on the chart.
  final double maxHeight;

  /// Whether the words go into [width] with none cut, and no taller than
  /// [maxHeight].
  bool _fits(
    BuildContext context,
    TextStyle? style,
    double width,
    double padding,
  ) {
    final words = recordingText(state);
    final painter = TextPainter(
      text: TextSpan(
        text: words,
        style: DefaultTextStyle.of(context).style.merge(style),
      ),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
    )..layout(maxWidth: width < 0 ? 0 : width);
    // A word broken in two: its first and last letter are on other lines.
    var whole = true;
    for (final word in RegExp(r'[^ ]+').allMatches(words)) {
      final boxes = painter.getBoxesForSelection(
        TextSelection(baseOffset: word.start, extentOffset: word.end),
      );
      if ({for (final b in boxes) b.top.round()}.length > 1) whole = false;
    }
    final height = painter.height + padding;
    painter.dispose();
    return whole && height <= maxHeight;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final paused = state != RecordingState.recording;
    final style = theme.textTheme.titleSmall?.copyWith(
      color: theme.colorScheme.onSurface,
      fontWeight: FontWeight.w700,
    );
    final dot = sizes.gapSmall * 1.5;
    final mark = Container(
      key: Key(paused ? 'recordingRing' : 'recordingChipDot'),
      width: dot,
      height: dot,
      decoration: BoxDecoration(
        color: paused ? null : colors.mob,
        border: paused
            ? Border.all(color: colors.stale, width: sizes.noteBorder)
            : null,
        shape: BoxShape.circle,
      ),
    );
    // A stadium's round ends would cut the words of two or three lines.
    final shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(sizes.button / 2),
      side: BorderSide(
        color: theme.colorScheme.outline,
        width: sizes.noteBorder,
      ),
    );
    return LayoutBuilder(
      builder: (context, box) {
        bool fits(double taken, double padding) =>
            _fits(context, style, box.maxWidth - taken, padding);
        final beside = dot + sizes.gapSmall;
        // As roomy as fits: the mark beside the words, then with less
        // space at the sides, then over them; else the mark alone.
        final look = fits(2 * sizes.gap + beside, sizes.gapSmall)
            ? _Look.beside
            : fits(2 * sizes.gapSmall + beside, sizes.gapSmall)
            ? _Look.close
            : fits(2 * sizes.gapSmall, dot + 2 * sizes.gapSmall)
            ? _Look.under
            : _Look.markOnly;
        final words = look != _Look.markOnly;
        final text = Text(recordingText(state), style: style);
        return Material(
          color: colors.panel,
          shape: shape,
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: ConstrainedBox(
              constraints: BoxConstraints(
                minHeight: sizes.button,
                minWidth: words ? sizes.tapFloor : sizes.button,
              ),
              child: Padding(
                padding: EdgeInsets.symmetric(
                  horizontal: switch (look) {
                    _Look.beside => sizes.gap,
                    _Look.close || _Look.under => sizes.gapSmall,
                    _Look.markOnly => 0,
                  },
                  vertical: sizes.gapSmall / 2,
                ),
                child: switch (look) {
                  _Look.beside || _Look.close => Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      mark,
                      SizedBox(width: sizes.gapSmall),
                      Flexible(child: text),
                    ],
                  ),
                  _Look.under => Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      mark,
                      SizedBox(height: sizes.gapSmall),
                      text,
                    ],
                  ),
                  _Look.markOnly => Center(
                    widthFactor: 1,
                    heightFactor: 1,
                    child: Semantics(label: recordingText(state), child: mark),
                  ),
                },
              ),
            ),
          ),
        );
      },
    );
  }
}
