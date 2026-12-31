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
const unsignedBody = 'Install only if you trust where it came from.';
const differentAuthorBody =
    'Signed by a different author than your version. Install only if you '
    'trust it.';

/// The first sentence of [description]: what the plugin does, in one line.
String oneLine(String description) {
  final end = RegExp(r'[.!?](\s|$)|\n').firstMatch(description);
  if (end == null) return description.trim();
  return description.substring(0, end.start + 1).trim();
}

class InstallScreen extends StatefulWidget {
  const InstallScreen({super.key, required this.api, required this.offer});

  final EngineApi api;
  final InstallOfferDto offer;

  @override
  State<InstallScreen> createState() => _InstallScreenState();
}

class _InstallScreenState extends State<InstallScreen> {
  bool _turnOn = true;
  bool _details = false;
  final _scroll = ScrollController();
  bool _busy = false;

  /// An install was tried and failed. The engine used the offer up, so the
  /// screen offers to choose the file again and never tries the token twice.
  String? _failed;

  InstallOfferDto get _offer => widget.offer;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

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
        // The reason is at the top.
        if (_scroll.hasClients) _scroll.jumpTo(0);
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
    // What an update leaves out: all it may do was agreed to before.
    final nothingNew =
        update &&
        !other &&
        permissions.isEmpty &&
        hosts.isEmpty &&
        memoryFrom == null &&
        storageFrom == null;
    final buttons = Wrap(
      spacing: sizes.gap,
      runSpacing: sizes.gap,
      children: [
        pluginButton(
          context,
          key: const Key('installCancelButton'),
          label: 'Cancel',
          onPressed: _busy
              ? null
              : () => Navigator.of(context).pop(InstallResult.cancelled),
        ),
        if (_failed != null)
          pluginButton(
            context,
            key: const Key('chooseAgainButton'),
            label: 'Choose the file again',
            filled: true,
            onPressed: () => Navigator.of(context).pop(InstallResult.again),
          )
        else if (!downgrade)
          pluginButton(
            context,
            key: const Key('installButton'),
            label: update ? 'Update' : 'Install',
            filled: true,
            onPressed: _busy ? null : _install,
          ),
      ],
    );
    final content = <Widget>[
      IconTitle(
        icon: pluginIcon(m.icon),
        title: m.name,
        style: sizes.sectionTitle(theme.textTheme),
      ),
      SizedBox(height: sizes.gapSmall),
      Text('Version ${m.version}', style: title),
      if (_failed != null)
        plainNotice(context, _failed!, key: const Key('installError')),
      if (m.description.isNotEmpty) ...[
        SizedBox(height: sizes.gapSmall),
        Text(oneLine(m.description), style: detail),
      ],
      if (downgrade)
        plainNotice(
          context,
          'This version is not newer than the one you have.',
          key: const Key('installError'),
        )
      else ...[
        // Over the list, so it is read before the button however long the
        // list is.
        if (_warn)
          PluginNotice(
            key: const Key('unsignedWarning'),
            children: [
              Text(
                other ? differentAuthorTitle : unsignedTitle,
                style: sizes.sectionTitle(theme.textTheme),
              ),
              SizedBox(height: sizes.gapSmall),
              Text(other ? differentAuthorBody : unsignedBody, style: title),
            ],
          ),
        if (!nothingNew) ...[
          PluginHeading(
            update
                ? 'New in this version:'
                : _warn
                ? 'It can:'
                : 'It asks to:',
          ),
          if (!update && permissions.isEmpty)
            Text('It asks for no permissions.', style: detail),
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
      SizedBox(height: sizes.gap),
      if (!downgrade && _failed == null)
        PluginSwitchRow(
          switchKey: const Key('turnOnNowSwitch'),
          title: 'Turn on now',
          value: _turnOn,
          onChanged: _busy ? null : (v) => setState(() => _turnOn = v),
        ),
      Align(
        alignment: Alignment.centerLeft,
        child: TextButton.icon(
          key: const Key('installDetails'),
          style: TextButton.styleFrom(
            minimumSize: Size(sizes.button, sizes.button),
          ),
          onPressed: () => setState(() => _details = !_details),
          icon: Icon(_details ? Icons.expand_less : Icons.expand_more),
          iconAlignment: IconAlignment.end,
          label: const Text('Details'),
        ),
      ),
      if (_details) ...[
        if (m.description != oneLine(m.description))
          Text(m.description, style: detail),
        Text('By ${m.author}', style: detail),
        Text('Licence: ${m.licence}', style: detail),
        if (_offer.signed && fingerprint != null)
          Text('Signed. Key: $fingerprint', style: detail)
        else if (_offer.signed)
          Text('Signed', style: detail),
        Text(
          'Asks for up to ${megabytes(m.memoryBytes)} of memory and '
          '${megabytes(m.storageBytes)} of storage.',
          style: detail,
        ),
      ],
    ];
    return DhruvaPage(
      api: widget.api,
      title: update ? 'Update plugin' : 'Install plugin',
      // The buttons stay in view at the foot; in a very low window they
      // scroll with the rest, to leave it room.
      child: LayoutBuilder(
        builder: (context, box) {
          final pinned = box.maxHeight >= sizes.button * 6;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: SingleChildScrollView(
                  key: const Key('installBody'),
                  controller: _scroll,
                  padding: EdgeInsets.all(sizes.pagePad),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      ...content,
                      if (!pinned) ...[SizedBox(height: sizes.gap), buttons],
                    ],
                  ),
                ),
              ),
              if (pinned)
                DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border(top: BorderSide(color: theme.dividerColor)),
                  ),
                  child: Padding(
                    padding: EdgeInsets.symmetric(
                      horizontal: sizes.pagePad,
                      vertical: sizes.gap,
                    ),
                    child: buttons,
                  ),
                ),
            ],
          );
        },
      ),
    );
  }
}
