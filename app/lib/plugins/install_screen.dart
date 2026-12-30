// SPDX-License-Identifier: GPL-3.0-or-later

/// The install screen: what a plugin file is and what it may do, before
/// the person says Install. The engine already checked the file (spec §8.2).
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/icon_title.dart';
import 'plugin_icon.dart';
import 'plugin_widgets.dart';

/// How the install screen ended.
enum InstallResult {
  /// Installed (or updated).
  installed,

  /// The person said Cancel (or went back).
  cancelled,

  /// The install failed and the offer is used up: pick a file again.
  again,
}

const unsignedTitle = 'Not signed. Maker unknown.';

/// For an update signed by another maker: the file is signed.
const differentAuthorTitle = 'Maker unknown.';
const unsignedBody =
    'This plugin is not signed. Install it only if you trust where it came '
    'from. It will be able to:';
const differentAuthorBody =
    'This update is signed by a different author than the version you have. '
    'Install it only if you trust where it came from. It will be able to:';

class InstallScreen extends StatefulWidget {
  const InstallScreen({super.key, required this.api, required this.offer});

  final EngineApi api;
  final InstallOfferDto offer;

  @override
  State<InstallScreen> createState() => _InstallScreenState();
}

class _InstallScreenState extends State<InstallScreen> {
  bool _turnOn = true;
  bool _busy = false;

  /// An install was tried and failed. The engine used the offer up, so the
  /// screen offers to choose the file again and never tries the token twice.
  String? _failed;

  InstallOfferDto get _offer => widget.offer;

  /// Nobody vouches for the file: unsigned, an unsigned update, or another
  /// author's key (spec §8.3).
  bool get _warn =>
      !_offer.signed ||
      _offer.trust == TrustDto.unsignedUpdate ||
      _offer.trust == TrustDto.differentKey;

  Future<void> _install() async {
    if (_busy || _failed != null) return;
    setState(() => _busy = true);
    try {
      // A new key is accepted only here: the warning is on this screen and
      // the person pressed Install.
      await widget.api.pluginInstall(
        _offer.token,
        turnOn: _turnOn,
        acceptNewKey: _offer.trust == TrustDto.differentKey,
      );
      if (mounted) Navigator.of(context).pop(InstallResult.installed);
    } catch (e) {
      if (mounted) {
        setState(() {
          _busy = false;
          _failed = errorText(e);
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final m = _offer.manifest;
    final detail = sizes.rowDetail(theme.textTheme);
    final title = sizes.rowTitle(theme.textTheme);
    final downgrade = _offer.trust == TrustDto.downgrade;
    final update = _offer.trust != TrustDto.newPlugin;
    final reasons = {for (final p in m.permissions) p.permission: p.reason};
    // A new author takes over everything the manifest asks for, so a
    // different-key update lists all of it, not only what is new.
    final other = _offer.trust == TrustDto.differentKey;
    final permissions = other
        ? [for (final p in m.permissions) p.permission]
        : _offer.newPermissions;
    final hosts = other ? m.hosts : _offer.newHosts;
    final memoryFrom = _offer.memoryRaisedFromBytes;
    final storageFrom = _offer.storageRaisedFromBytes;
    final fingerprint = _offer.keyFingerprint;
    final cancel = pluginButton(
      context,
      key: const Key('installCancelButton'),
      label: 'Cancel',
      onPressed: _busy
          ? null
          : () => Navigator.of(context).pop(InstallResult.cancelled),
    );
    return DhruvaPage(
      api: widget.api,
      title: update ? 'Update plugin' : 'Install plugin',
      child: SingleChildScrollView(
        padding: EdgeInsets.all(sizes.pagePad),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            IconTitle(
              icon: pluginIcon(m.icon),
              title: m.name,
              style: theme.textTheme.headlineSmall?.copyWith(
                fontWeight: FontWeight.w800,
              ),
            ),
            SizedBox(height: sizes.gapSmall),
            Text('Version ${m.version}', style: title),
            Text('By ${m.author}', style: detail),
            Text('Licence: ${m.licence}', style: detail),
            if (m.description.isNotEmpty) ...[
              SizedBox(height: sizes.gapSmall),
              Text(m.description, style: detail),
            ],
            SizedBox(height: sizes.gapSmall),
            if (_offer.signed && fingerprint != null)
              Text('Signed. Key: $fingerprint', style: detail)
            else if (_offer.signed)
              Text('Signed', style: detail)
            else
              Text('Not signed', style: detail),
            SizedBox(height: sizes.gapSmall),
            Text(
              'Asks for up to ${megabytes(m.memoryBytes)} of memory and '
              '${megabytes(m.storageBytes)} of storage.',
              style: detail,
            ),
            if (downgrade)
              plainNotice(
                context,
                'This version is not newer than the one you have.',
                key: const Key('installError'),
              )
            else ...[
              if (_warn)
                PluginNotice(
                  key: const Key('unsignedWarning'),
                  children: [
                    Text(
                      other ? differentAuthorTitle : unsignedTitle,
                      style: theme.textTheme.titleLarge?.copyWith(
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                    SizedBox(height: sizes.gapSmall),
                    Text(
                      other ? differentAuthorBody : unsignedBody,
                      style: title,
                    ),
                  ],
                )
              else
                PluginHeading(update ? 'New in this version:' : 'It asks to:'),
              if (permissions.isEmpty)
                Text('No new permissions.', style: detail),
              for (final p in permissions)
                PermissionEntry(permission: p, reason: reasons[p]),
              if (hosts.isNotEmpty) ...[
                SizedBox(height: sizes.gapSmall),
                Text('Internet hosts it can use:', style: title),
                for (final h in hosts) Text(h, style: detail),
              ],
              // Limits count as new too: an update never gets more than the
              // person agreed to without asking (spec §8.3).
              if (memoryFrom != null || storageFrom != null) ...[
                SizedBox(height: sizes.gapSmall),
                if (memoryFrom != null)
                  Text(
                    'Memory: ${megabytes(memoryFrom)} \u2192 '
                    '${megabytes(m.memoryBytes)}',
                    key: const Key('memoryRaised'),
                    style: title,
                  ),
                if (storageFrom != null)
                  Text(
                    'Storage: ${megabytes(storageFrom)} \u2192 '
                    '${megabytes(m.storageBytes)}',
                    key: const Key('storageRaised'),
                    style: title,
                  ),
              ],
              if (_offer.positionAndNetwork) ...[
                SizedBox(height: sizes.gap),
                Text(
                  "It can send your boat's position to: ${m.hosts.join(', ')}",
                  key: const Key('positionAndNetwork'),
                  style: title,
                ),
              ],
            ],
            if (_failed != null)
              plainNotice(context, _failed!, key: const Key('installError')),
            SizedBox(height: sizes.gap),
            if (!downgrade && _failed == null)
              PluginSwitchRow(
                switchKey: const Key('turnOnNowSwitch'),
                title: 'Turn on now',
                value: _turnOn,
                onChanged: _busy ? null : (v) => setState(() => _turnOn = v),
              ),
            SizedBox(height: sizes.gap),
            Wrap(
              spacing: sizes.gap,
              runSpacing: sizes.gap,
              children: [
                cancel,
                if (_failed != null)
                  pluginButton(
                    context,
                    key: const Key('chooseAgainButton'),
                    label: 'Choose the file again',
                    filled: true,
                    onPressed: () =>
                        Navigator.of(context).pop(InstallResult.again),
                  )
                else if (!downgrade)
                  pluginButton(
                    context,
                    key: const Key('installButton'),
                    label: 'Install',
                    filled: true,
                    onPressed: _busy ? null : _install,
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
