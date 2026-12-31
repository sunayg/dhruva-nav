// SPDX-License-Identifier: GPL-3.0-or-later

/// Settings → Plugins: the master switch, "Plugins may use the internet",
/// every plugin with its state and switch, and the way to install one.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/settings_platform.dart';
import '../theme.dart';
import '../widgets/page_ink.dart';
import '../widgets/dhruva_page.dart';
import 'install_screen.dart';
import 'plugin_icon.dart';
import 'plugin_settings_page.dart';
import 'plugin_widgets.dart';

const tooBigText = 'This file is too big to be a plugin.';
const _noPicker =
    "The file picker isn't available here. Copy the plugin file to this "
    'device and try again.';

class PluginsScreen extends StatefulWidget {
  const PluginsScreen({super.key, required this.api, this.platform});

  final EngineApi api;
  final SettingsPlatform? platform;

  @override
  State<PluginsScreen> createState() => _PluginsScreenState();
}

class _PluginsScreenState extends State<PluginsScreen> {
  List<PluginInfoDto> _plugins = const [];
  bool _master = true;
  bool _internet = true;
  String? _offReason;
  String? _error;
  bool _busy = false;
  StreamSubscription<EngineEventDto>? _sub;

  EngineApi get _api => widget.api;
  late final SettingsPlatform _platform =
      widget.platform ?? DefaultSettingsPlatform();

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
    String? error;
    var plugins = _plugins;
    var master = _master;
    var internet = _internet;
    try {
      plugins = await _api.plugins();
      master = await _api.pluginsMasterOn();
      internet = await _api.pluginsInternetOn();
    } catch (e) {
      error = errorText(e);
    }
    if (!mounted) return;
    setState(() {
      _plugins = plugins;
      _master = master;
      _internet = internet;
      _offReason = _api.pluginsOffReason();
      if (error != null) _error = error;
    });
  }

  /// Run an engine call, then read the list again; a failure shows.
  Future<void> _run(Future<void> Function() call) async {
    String? failed;
    try {
      await call();
    } catch (e) {
      failed = errorText(e);
    }
    if (!mounted) return;
    await _load();
    if (mounted) setState(() => _error = failed);
  }

  Future<void> _install() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      // "Choose the file again" after a failed install comes back here.
      while (mounted) {
        final again = await _pickAndInstall();
        if (!again) break;
      }
    } finally {
      if (mounted) setState(() => _busy = false);
      await _load();
    }
  }

  /// Pick a file, have the engine check it, show the install screen. True
  /// if the person asked to choose the file again.
  Future<bool> _pickAndInstall() async {
    final PickedPluginFile? file;
    try {
      file = await _platform.pickPluginFile();
    } on PickerUnavailable {
      if (mounted) setState(() => _error = _noPicker);
      return false;
    }
    if (file == null || !mounted) return false;
    // Too big is known before a byte is read.
    final size = file.size;
    if (size != null && size > pluginPackageMaxBytes) {
      setState(() => _error = tooBigText);
      return false;
    }
    InstallOfferDto offer;
    try {
      offer = await _api.pluginInspect(await file.read());
    } on PluginFileTooBig {
      if (mounted) setState(() => _error = tooBigText);
      return false;
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
      return false;
    }
    if (!mounted) return false;
    final result = await Navigator.of(context).push(
      MaterialPageRoute<InstallResult>(
        builder: (_) => InstallScreen(api: _api, offer: offer),
      ),
    );
    return result == InstallResult.again;
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return DhruvaPage(
      key: const Key('pluginsPage'),
      api: _api,
      title: 'Plugins',
      // One sliver holding the whole page: it scrolls like the other
      // Settings pages (a viewport) and builds every row at once.
      child: CustomScrollView(
        slivers: [
          SliverPadding(
            padding: EdgeInsets.all(sizes.pagePad),
            sliver: SliverToBoxAdapter(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (_offReason != null)
                    plainNotice(
                      context,
                      _offReason!,
                      key: const Key('pluginsOff'),
                    ),
                  PluginSwitchRow(
                    switchKey: const Key('pluginsMasterSwitch'),
                    title: 'Plugins',
                    value: _master,
                    onChanged: (on) {
                      setState(() => _master = on);
                      _run(() => _api.pluginsSetMaster(on));
                    },
                  ),
                  PluginSwitchRow(
                    switchKey: const Key('pluginsInternetSwitch'),
                    title: 'Plugins may use the internet',
                    value: _internet,
                    onChanged: (on) {
                      setState(() => _internet = on);
                      _run(() => _api.pluginsSetInternet(on));
                    },
                  ),
                  SizedBox(height: sizes.gap),
                  Align(
                    alignment: Alignment.centerLeft,
                    child: pluginButton(
                      context,
                      key: const Key('installPluginButton'),
                      label: 'Install a plugin',
                      filled: true,
                      onPressed: _busy ? null : _install,
                    ),
                  ),
                  if (_error != null)
                    plainNotice(
                      context,
                      _error!,
                      key: const Key('pluginsError'),
                    ),
                  const PluginHeading('Installed'),
                  if (_plugins.isEmpty)
                    Text(
                      'No plugins installed.',
                      style: sizes.rowDetail(theme.textTheme),
                    ),
                  for (final p in _plugins) _row(context, sizes, theme, p),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _row(
    BuildContext context,
    DhruvaSizes sizes,
    ThemeData theme,
    PluginInfoDto p,
  ) {
    final on =
        p.state == PluginStateDto.running ||
        p.state == PluginStateDto.starting ||
        p.state == PluginStateDto.stopped;
    final off = p.state == PluginStateDto.turnedOff;
    // The master switch greys every row: none can be changed.
    final enabled = _master;
    final row = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        PageInk(
          reach: sizes.pagePad,
          key: Key('pluginRow_${p.id}'),
          onTap: () => Navigator.of(context).push(
            MaterialPageRoute<void>(
              builder: (_) => PluginSettingsPage(api: _api, id: p.id),
            ),
          ),
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.tile),
            child: Row(
              children: [
                Icon(pluginIcon(p.icon), size: sizes.icon),
                SizedBox(width: sizes.gap),
                Expanded(
                  child: Padding(
                    padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(p.name, style: sizes.rowTitle(theme.textTheme)),
                        Text(
                          'Version ${p.version} · ${p.author}',
                          style: sizes.rowDetail(theme.textTheme),
                        ),
                        Text(
                          stateText(p),
                          style: sizes.rowDetail(theme.textTheme),
                        ),
                      ],
                    ),
                  ),
                ),
                SizedBox(width: sizes.gapLarge),
                Switch(
                  key: Key('pluginSwitch_${p.id}'),
                  value: on,
                  onChanged: enabled
                      ? (v) => _run(
                          () => off || v
                              ? _api.pluginTurnOn(p.id)
                              : _api.pluginSetOn(p.id, false),
                        )
                      : null,
                ),
              ],
            ),
          ),
        ),
        if (off && enabled)
          Align(
            alignment: Alignment.centerLeft,
            child: pluginButton(
              context,
              key: Key('turnOnAgain_${p.id}'),
              label: 'Turn on',
              onPressed: () => _run(() => _api.pluginTurnOn(p.id)),
            ),
          ),
      ],
    );
    return enabled ? row : Opacity(opacity: 0.5, child: row);
  }
}
