// SPDX-License-Identifier: GPL-3.0-or-later

/// The app half of a plugin's file pick. The engine sends a `pickFile`
/// event; nothing opens by itself. Right after a person's press in that
/// plugin's panel or on its button, the picker opens at once, one for each
/// press. Any other time a strip, in the drafts strip's place,
/// says "`Plugin name` asks for a file · Choose"; the app's own picker (the
/// same seam as GPX import and plugin packages) opens only when a person
/// taps Choose, with the plugin's name in the title, and the engine is told
/// the path, or null on cancel, dismissal or any failure. While a Dhruva
/// alarm sounds no picker opens and a request is answered null at once.
/// One picker at a time; a new request from a plugin replaces its earlier
/// one (answered null).
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/settings_platform.dart';
import '../theme.dart';

class PluginFileRequest {
  const PluginFileRequest({
    required this.plugin,
    required this.pluginName,
    required this.req,
    required this.title,
    required this.extensions,
  });

  final String plugin;
  final String pluginName;
  final int req;
  final String title;
  final List<String> extensions;
}

class PluginFilePicks extends ChangeNotifier {
  PluginFilePicks({
    required this.api,
    required this.platform,
    required this.alarmSounding,
    required Listenable alarmChanges,
    required this.say,
    this.takePress,
  }) : _alarmChanges = alarmChanges {
    _wasSounding = alarmSounding();
    alarmChanges.addListener(_alarmChanged);
  }

  final EngineApi api;
  final SettingsPlatform platform;
  final bool Function() alarmSounding;
  final void Function(String message) say;

  /// Whether a person has just pressed something of this plugin's; the press
  /// is used up. Null: never.
  final bool Function(String plugin)? takePress;
  final Listenable _alarmChanges;
  bool _wasSounding = false;
  bool _disposed = false;

  final _pending = <PluginFileRequest>[];

  /// Requests waiting for a tap, oldest first.
  List<PluginFileRequest> get pending => List.unmodifiable(_pending);

  /// A picker is open now.
  bool picking = false;

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  void _alarmChanged() {
    final now = alarmSounding();
    if (now && !_wasSounding) {
      final all = List.of(_pending);
      _pending.clear();
      for (final r in all) {
        unawaited(_answer(r.req, null));
      }
      _changed();
    }
    _wasSounding = now;
  }

  /// Handle a `pickFile` event: opens the picker for a person's press, else
  /// queues a request.
  Future<void> handle(PluginEventDto e) async {
    final req = e.req;
    final plugin = e.plugin;
    if (req == null || plugin == null) return;
    final id = req.toInt();
    final asked = takePress?.call(plugin) ?? false;
    if (alarmSounding()) {
      await _answer(id, null);
      return;
    }
    final name = await _pluginName(plugin);
    if (_disposed || alarmSounding()) {
      await _answer(id, null);
      return;
    }
    final earlier = _pending.where((r) => r.plugin == plugin).toList();
    _pending.removeWhere((r) => r.plugin == plugin);
    for (final r in earlier) {
      unawaited(_answer(r.req, null));
    }
    final request = PluginFileRequest(
      plugin: plugin,
      pluginName: name,
      req: id,
      title: e.title ?? 'Choose a file',
      extensions: e.extensions,
    );
    _pending.add(request);
    if (asked && !picking) {
      await choose(request);
    } else {
      _changed();
    }
  }

  /// A person said no.
  void dismiss(PluginFileRequest r) {
    if (!_pending.remove(r)) return;
    _changed();
    unawaited(_answer(r.req, null));
  }

  /// A person tapped Choose: open the picker.
  Future<void> choose(PluginFileRequest r) async {
    if (picking || !_pending.contains(r)) return;
    if (alarmSounding()) {
      dismiss(r);
      return;
    }
    _pending.remove(r);
    picking = true;
    _changed();
    String? path;
    try {
      path = await platform.pickPluginDataFile(
        title: '${r.pluginName}: ${r.title}',
        extensions: r.extensions,
      );
    } on PickerWrongType catch (err) {
      say('Choose a ${err.allowed.map((e) => '.$e').join(' or ')} file.');
    } catch (err) {
      // Cancelled, or no picker here: the plugin is told "no file".
      debugPrint('Plugin file pick: $err');
    } finally {
      picking = false;
    }
    _changed();
    await _answer(r.req, path);
  }

  Future<String> _pluginName(String id) async {
    try {
      for (final p in await api.plugins()) {
        if (p.id == id) return p.name;
      }
    } catch (_) {
      // Fall back to the id.
    }
    return id;
  }

  Future<void> _answer(int req, String? path) async {
    try {
      await api.pluginFilePicked(req, path);
    } catch (err) {
      debugPrint('Plugin file pick: could not answer: $err');
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _alarmChanges.removeListener(_alarmChanged);
    for (final r in _pending) {
      unawaited(_answer(r.req, null));
    }
    _pending.clear();
    super.dispose();
  }
}

/// "`Plugin name` asks for a file · Choose", with a way to say no.
class FilePickStrip extends StatelessWidget {
  const FilePickStrip({
    super.key,
    required this.request,
    required this.more,
    required this.busy,
    required this.onChoose,
    required this.onDismiss,
  });

  final PluginFileRequest request;

  /// How many more requests wait behind it.
  final int more;

  /// A picker is open: Choose waits.
  final bool busy;
  final VoidCallback onChoose;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    return Material(
      key: const Key('filePickStrip'),
      color: scheme.surface,
      child: Container(
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
        ),
        child: Row(
          children: [
            Expanded(
              child: InkWell(
                key: const Key('filePickChoose'),
                onTap: busy ? null : onChoose,
                child: Container(
                  constraints: BoxConstraints(minHeight: sizes.draftStripMin),
                  padding: EdgeInsets.symmetric(
                    horizontal: sizes.noticePad,
                    vertical: sizes.gapSmall,
                  ),
                  child: Row(
                    children: [
                      Icon(Icons.folder_open, color: scheme.primary),
                      SizedBox(width: sizes.gap),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              'Choose a file for ${request.pluginName}',
                              maxLines: 3,
                              overflow: TextOverflow.ellipsis,
                              style: theme.textTheme.titleMedium?.copyWith(
                                color: scheme.primary,
                                fontWeight: FontWeight.w800,
                              ),
                            ),
                            Text(
                              request.title,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: theme.textTheme.bodySmall?.copyWith(
                                color: scheme.onSurfaceVariant,
                              ),
                            ),
                            if (more > 0)
                              Text(
                                'and $more more',
                                style: theme.textTheme.bodySmall?.copyWith(
                                  color: scheme.onSurfaceVariant,
                                ),
                              ),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
            IconButton(
              key: const Key('filePickDismiss'),
              tooltip: 'No',
              constraints: BoxConstraints(
                minWidth: sizes.tapFloor,
                minHeight: sizes.tapFloor,
              ),
              onPressed: onDismiss,
              icon: Icon(Icons.close, color: scheme.onSurface),
            ),
          ],
        ),
      ),
    );
  }
}
