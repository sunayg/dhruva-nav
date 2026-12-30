// SPDX-License-Identifier: GPL-3.0-or-later

/// One plugin's page: what it is, what it may do (each permission can be
/// turned off), its settings page, and Remove.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'plugin_icon.dart';
import 'plugin_widgets.dart';
import 'schema_form.dart';

class PluginSettingsPage extends StatefulWidget {
  const PluginSettingsPage({super.key, required this.api, required this.id});

  final EngineApi api;
  final String id;

  @override
  State<PluginSettingsPage> createState() => _PluginSettingsPageState();
}

class _PluginSettingsPageState extends State<PluginSettingsPage> {
  PluginInfoDto? _plugin;
  bool _loaded = false;
  String? _schema;
  String _values = '{}';
  String? _error;
  StreamSubscription<EngineEventDto>? _sub;

  EngineApi get _api => widget.api;

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      if (e.kind == EngineEventKind.plugins &&
          e.plugin?.kind == PluginEventKind.stateChanged &&
          mounted) {
        _load();
      }
    });
    _load();
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  Future<void> _load() async {
    PluginInfoDto? plugin;
    String? schema;
    var values = '{}';
    String? error;
    try {
      final all = await _api.plugins();
      for (final p in all) {
        if (p.id == widget.id) plugin = p;
      }
      if (plugin != null) {
        schema = _api.pluginSettingsSchema(widget.id);
        if (schema != null) values = await _api.pluginSettings(widget.id);
      }
    } catch (e) {
      error = errorText(e);
    }
    if (!mounted) return;
    setState(() {
      _plugin = plugin;
      _schema = schema;
      _values = values;
      _error = error;
      _loaded = true;
    });
  }

  /// Run an engine call; show its error; read again.
  Future<void> _run(Future<void> Function() call) async {
    String? failed;
    try {
      await call();
    } catch (e) {
      failed = errorText(e);
    }
    if (!mounted) return;
    await _load();
    if (mounted && failed != null) setState(() => _error = failed);
  }

  Future<void> _remove(PluginInfoDto p) async {
    final ok = await confirmDelete(
      context,
      title: 'Remove ${p.name}?',
      body:
          'Its settings, files and waiting suggestions are deleted. '
          'This cannot be undone.',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    String? failed;
    try {
      await _api.pluginRemove(p.id);
    } catch (e) {
      failed = errorText(e);
    }
    if (!mounted) return;
    if (failed == null) {
      await Navigator.of(context).maybePop();
      if (!mounted) return;
    }
    await _load();
    if (mounted && failed != null) setState(() => _error = failed);
  }

  @override
  Widget build(BuildContext context) {
    final p = _plugin;
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final detail = sizes.rowDetail(theme.textTheme);
    return DhruvaPage(
      api: _api,
      title: p?.name ?? 'Plugin',
      icon: p == null ? null : pluginIcon(p.icon),
      child: SingleChildScrollView(
        padding: EdgeInsets.all(sizes.pagePad),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_error != null)
              plainNotice(context, _error!, key: const Key('pluginError')),
            if (p == null && _loaded && _error == null)
              plainNotice(context, 'This plugin is not installed.'),
            if (p != null) ...[
              Text(
                stateText(p),
                key: const Key('pluginState'),
                style: sizes.rowTitle(theme.textTheme),
              ),
              SizedBox(height: sizes.gapSmall),
              Text('Version ${p.version}', style: detail),
              Text('By ${p.author}', style: detail),
              Text('Licence: ${p.licence}', style: detail),
              Text(
                p.signed
                    ? (p.keyFingerprint == null
                          ? 'Signed'
                          : 'Signed. Key: ${p.keyFingerprint}')
                    : 'Not signed',
                style: detail,
              ),
              if (p.memoryBytes > 0)
                Text(
                  'Memory in use: ${megabytes(p.memoryBytes)}',
                  style: detail,
                ),
              Text(
                storageLine(p.storageUsedBytes, p.storageBytes),
                style: detail,
              ),
              const PluginHeading('Permissions'),
              if (p.permissions.isEmpty)
                Text('It asks for no permissions.', style: detail),
              for (final perm in p.permissions)
                PluginSwitchRow(
                  switchKey: Key('permSwitch_${perm.permission.name}'),
                  title: permissionWords(perm.permission),
                  detail: perm.reason,
                  value: perm.granted,
                  onChanged: (on) =>
                      _run(() => _api.pluginRevoke(p.id, perm.permission, !on)),
                ),
              if (p.permissions.any(
                (x) => x.permission == PermissionDto.notices,
              ))
                PluginSwitchRow(
                  switchKey: const Key('muteNoticesSwitch'),
                  title: 'Mute the sound of its notices',
                  value: p.noticesMuted,
                  onChanged: (m) => _run(() => _api.pluginMuteNotices(p.id, m)),
                ),
              const PluginHeading('Settings'),
              if (_schema == null)
                Text(
                  'Settings show while the plugin is running.',
                  key: const Key('noSettings'),
                  style: detail,
                )
              else
                SchemaForm(
                  key: ValueKey(_schema),
                  schemaJson: _schema!,
                  valuesJson: _values,
                  onSave: (json) async {
                    await _api.pluginSetSettings(p.id, json);
                  },
                ),
              SizedBox(height: sizes.sectionGap),
              if (p.builtIn)
                Text('A built-in plugin cannot be removed.', style: detail)
              else
                Align(
                  alignment: Alignment.centerLeft,
                  child: pluginButton(
                    context,
                    key: const Key('removePluginButton'),
                    label: 'Remove plugin',
                    onPressed: () => _remove(p),
                  ),
                ),
            ],
          ],
        ),
      ),
    );
  }
}
