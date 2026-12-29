// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's notice: a banner in the strips column, under every safety
/// strip, always headed by the plugin's name. Its sound is a quiet one of
/// its own ([NoticeSound]), never the alarm's, and never while a Dhruva
/// alarm sounds. A notice never takes the screen and never reaches the
/// alarm path.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import 'notice_sound.dart';

/// Holds the notice on show and plays its sound by the rules.
class NoticeCenter extends ChangeNotifier {
  /// [alarmSounding] says whether any Dhruva alarm sounds (or may still
  /// sound: the fail-safe reading); [alarmChanges] fires when it may have
  /// changed.
  NoticeCenter({
    required this.api,
    required this.sound,
    required this.alarmSounding,
    required Listenable alarmChanges,
  }) : _alarmChanges = alarmChanges {
    _wasSounding = alarmSounding();
    alarmChanges.addListener(_alarmChanged);
  }

  final EngineApi api;
  final NoticeSound sound;
  final bool Function() alarmSounding;
  final Listenable _alarmChanges;
  bool _wasSounding = false;
  bool _disposed = false;

  /// The notice on show, if any.
  PluginNoticeDto? current;

  void _alarmChanged() {
    final now = alarmSounding();
    if (now && !_wasSounding) _stop();
    _wasSounding = now;
  }

  void _stop() {
    unawaited(
      sound.stop().catchError((Object e) {
        debugPrint('Notice sound: stop failed: $e');
      }),
    );
  }

  /// A notice came from the engine.
  void raise(PluginNoticeDto n) {
    current = n;
    if (!_disposed) notifyListeners();
    if (n.sound) unawaited(_play(n));
  }

  void dismiss() {
    if (current == null) return;
    current = null;
    if (!_disposed) notifyListeners();
  }

  /// What notice [id] said is over: it goes, if it is still the one on show.
  void over(int id) {
    if (current?.id.toInt() != id) return;
    _stop();
    dismiss();
  }

  Future<void> _play(PluginNoticeDto n) async {
    try {
      if (alarmSounding()) return;
      // Asked now, not remembered: a plugin may have been muted a moment
      // ago.
      final infos = await api.plugins();
      if (_disposed || alarmSounding()) return;
      for (final i in infos) {
        if (i.id == n.plugin && i.noticesMuted) return;
      }
      await sound.play();
      // An alarm may have started while the sound was starting.
      if (alarmSounding()) await sound.stop();
    } catch (e) {
      // The sound is an extra; the banner is shown regardless.
      debugPrint('Notice sound: $e');
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _alarmChanges.removeListener(_alarmChanged);
    _stop();
    super.dispose();
  }
}

/// The banner: "`Plugin name`: `title`", the text, "and `n` more" when the
/// plugin raised more that were folded in, and a close button.
class NoticeBanner extends StatelessWidget {
  const NoticeBanner({super.key, required this.notice, required this.onClose});

  final PluginNoticeDto notice;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = theme.extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final warn = notice.level == PluginLevelDto.warning;
    final accent = warn ? colors.warning : scheme.primary;
    // Dhruva's own come with no plugin, and say it all in their text.
    final own = notice.plugin.isEmpty;
    return Material(
      key: const Key('noticeBanner'),
      color: scheme.surface,
      child: Container(
        constraints: BoxConstraints(minHeight: sizes.noticeMin),
        padding: EdgeInsets.only(left: sizes.noticePad),
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: accent, width: 3)),
        ),
        child: Row(
          children: [
            Icon(
              warn ? Icons.warning_amber : Icons.info_outline,
              color: accent,
            ),
            SizedBox(width: sizes.gap),
            Expanded(
              child: Padding(
                padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      own
                          ? notice.text
                          : '${notice.pluginName}: ${notice.title}',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.titleMedium?.copyWith(
                        color: accent,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                    if (!own && notice.text.isNotEmpty)
                      Text(
                        notice.text,
                        maxLines: 3,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.bodyMedium?.copyWith(
                          color: scheme.onSurface,
                        ),
                      ),
                    if (notice.folded > 0)
                      Text(
                        'and ${notice.folded} more',
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: scheme.onSurfaceVariant,
                        ),
                      ),
                  ],
                ),
              ),
            ),
            IconButton(
              key: const Key('noticeClose'),
              tooltip: 'Close',
              constraints: BoxConstraints(
                minWidth: sizes.tapFloor,
                minHeight: sizes.tapFloor,
              ),
              onPressed: onClose,
              icon: Icon(Icons.close, color: scheme.onSurface),
            ),
          ],
        ),
      ),
    );
  }
}
