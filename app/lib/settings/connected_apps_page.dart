// SPDX-License-Identifier: GPL-3.0-or-later

/// Settings → Connected apps: the AI apps a person let in, what each may
/// use, and the one place where a new one gets that yes. The gate is open
/// only while this page is in sight inside Dhruva, with no alarm over it.
/// Allow over a VPN lets apps on the person's other devices ask.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../alarm/full_screen_scope.dart';
import '../engine/engine_api.dart';
import '../layout/sidebar.dart';
import '../plugins/plugin_widgets.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'settings_widgets.dart';

/// How long the engine keeps the gate open.
const _openSeconds = 10 * 60;
const _closedText = 'Connecting has closed. Tap Connect an AI app again.';
const _damagedText = "The list of apps can't be read, so nobody is let in.";
const _noVpnText = 'No VPN found. Turn on Tailscale or another VPN.';
const _portText = 'Another program is using port 8725.';
const _stoppedText = "Dhruva's MCP server stopped. Turn this off and on again.";
const _needPositionText = 'Turn on Position first. It can read it.';
const _needRoutesText = 'Turn on Routes and marks first. It can read them.';
const _tellsPositionText =
    'This app could tell it where the boat is, and it can use the internet.';
const _forwardedText =
    'Something on this computer, such as Tailscale Funnel, is passing calls '
    'on to Dhruva. They are refused. Turn it off.';

/// Where the app being connected is.
enum _Where { computer, device }

const _months = [
  'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', //
  'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec',
];

/// "Last used today 14:20", in local time.
String lastUsedText(int? ms, DateTime now) {
  if (ms == null) return 'Not used yet';
  final at = DateTime.fromMillisecondsSinceEpoch(ms);
  String two(int n) => n.toString().padLeft(2, '0');
  final time = '${two(at.hour)}:${two(at.minute)}';
  if (at.year == now.year && at.month == now.month && at.day == now.day) {
    return 'Last used today $time';
  }
  final year = at.year == now.year ? '' : ' ${at.year}';
  return 'Last used ${at.day} ${_months[at.month - 1]}$year $time';
}

class ConnectedAppsPage extends StatefulWidget {
  const ConnectedAppsPage({super.key, required this.api});

  final EngineApi api;

  @override
  State<ConnectedAppsPage> createState() => _ConnectedAppsPageState();
}

class _ConnectedAppsPageState extends State<ConnectedAppsPage> {
  EngineApi get _api => widget.api;

  List<ConnectedApp> _apps = const [];
  bool _damaged = false;
  String? _error;
  bool _busy = false;

  /// The page's own Remove question is open. It covers the page, but the
  /// person has not left it.
  bool _confirming = false;

  /// The gate is open, or opening.
  bool _open = false;
  int _left = 0;
  Timer? _timer;
  StreamSubscription<GateEvent>? _sub;

  /// The app asking to be let in, and what the person has switched on.
  GateEvent? _request;
  bool _routes = false;
  bool _position = false;

  final _name = TextEditingController();
  String _proposed = '';

  /// The key of the Copy button last tapped.
  String? _copied;

  /// Allow over a VPN, asked once a second while the page is in sight.
  VpnStatus? _vpn;
  Timer? _poll;
  bool _inSight = false;
  bool _vpnBusy = false;
  String? _vpnError;

  /// Counts changes of the switch: an older answer is dropped.
  int _vpnAsked = 0;

  /// Picked only while the switch is on.
  _Where? _where;
  String _proposedDevice = '';
  final _deviceName = TextEditingController();

  /// The key shown once, for an app on another device. Kept only here, and
  /// only while connecting.
  String? _phoneKey;

  @override
  void initState() {
    super.initState();
    _sub = _api.gateEvents().listen(_onGate);
    _load();
    _poll = Timer.periodic(const Duration(seconds: 1), (_) {
      final state = WidgetsBinding.instance.lifecycleState;
      final hidden =
          state == AppLifecycleState.hidden ||
          state == AppLifecycleState.paused;
      if (_inSight && !hidden && !_vpnBusy) unawaited(_readVpn());
    });
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _shutIfHidden();
  }

  /// Out of sight, the gate shuts: a yes must never be waiting on a page the
  /// person can't see. Another window taking the focus is not this: the
  /// person has to go to the AI app. No `setState`: a build follows.
  void _shutIfHidden() {
    final side = SidebarScope.maybeOf(context);
    final current = ModalRoute.of(context)?.isCurrent ?? true;
    final shown =
        !FullScreenAlarmScope.upOf(context) &&
        (side?.shown ?? true) &&
        (_confirming || (current && (side?.onTop ?? true)));
    if (shown && !_inSight) unawaited(_readVpn());
    _inSight = shown;
    if (shown || !_open) return;
    _forget();
    _error = null;
    unawaited(_shut());
  }

  /// The gate is not open any more: what it showed goes, the key too.
  void _forget() {
    _timer?.cancel();
    _open = false;
    _request = null;
    _where = null;
    _phoneKey = null;
  }

  @override
  void dispose() {
    _sub?.cancel();
    _timer?.cancel();
    _poll?.cancel();
    _phoneKey = null;
    if (_open) unawaited(_shut());
    _name.dispose();
    _deviceName.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    var apps = const <ConnectedApp>[];
    var damaged = false;
    try {
      apps = await _api.connectedApps();
    } catch (e) {
      debugPrint('Dhruva: no list of connected apps: $e');
      damaged = true;
    }
    if (!mounted) return;
    setState(() {
      _apps = apps;
      _damaged = damaged;
    });
  }

  bool get _vpnOn => _vpn != null && _vpn!.state != VpnServerState.off;

  Future<void> _readVpn() async {
    final asked = _vpnAsked;
    final VpnStatus vpn;
    try {
      vpn = await _api.vpnStatus();
    } catch (e) {
      debugPrint('Dhruva: no VPN status: $e');
      return;
    }
    if (!mounted || asked != _vpnAsked) return;
    setState(() => _vpn = vpn);
    // Turned off elsewhere: nothing on another device can connect now.
    if (!_vpnOn &&
        _open &&
        (_where == _Where.device || _request?.device != null)) {
      unawaited(_shut());
      _closed();
    }
  }

  Future<void> _setVpn(bool on, {VpnChoice? pick}) async {
    if (_vpnBusy) return;
    _vpnAsked++;
    setState(() {
      _vpnBusy = true;
      _vpnError = null;
    });
    // At once, before the server has gone.
    if (!on && _open && (_where == _Where.device || _request?.device != null)) {
      unawaited(_shut());
      _closed();
    }
    String? failed;
    try {
      await _api.setVpnAllowed(on, pick: pick);
    } catch (e) {
      failed = errorText(e);
    }
    if (!mounted) return;
    _vpnAsked++;
    await _readVpn();
    if (!mounted) return;
    setState(() {
      _vpnBusy = false;
      _vpnError = failed;
    });
  }

  Future<void> _shut() async {
    try {
      await _api.closeGate();
    } catch (e) {
      debugPrint('Dhruva: the gate did not close: $e');
    }
  }

  /// Back to the "Connect an AI app" button.
  void _closed([String? why]) {
    setState(() {
      _forget();
      _error = why;
    });
  }

  void _onGate(GateEvent e) {
    if (!mounted || !_open) return;
    switch (e.kind) {
      case GateEventKind.closed:
        _closed(_closedText);
      case GateEventKind.request:
        setState(() {
          _request = e;
          _routes = false;
          _position = false;
          _error = null;
        });
    }
  }

  String _freeName([String base = 'AI app']) {
    final taken = {for (final a in _apps) a.name};
    var name = base;
    for (var n = 2; taken.contains(name); n++) {
      name = '$base $n';
    }
    return name;
  }

  String get _shownName {
    final typed = _name.text.trim();
    return typed.isEmpty ? _proposed : typed;
  }

  String get _line {
    // Quoted always, with what still means something inside quotes escaped.
    final path = _api.dhruvadPath.replaceAllMapped(
      RegExp(r'[\\"$`]'),
      (m) => '\\${m[0]}',
    );
    return '"$path" mcp --name "$_shownName"';
  }

  /// An app's name to show in quotes: it can't close them.
  static String _inQuotes(String name) => name
      .replaceAll(
        RegExp('["\u201C\u201D\u201E\u201F\u2033\uFF02\u301E\u301F\u3003]'),
        "'",
      )
      .replaceAll(RegExp(r'\s+'), ' ');

  Future<void> _connect() async {
    if (_busy || _open || FullScreenAlarmScope.upOf(context)) return;
    _proposed = _freeName();
    _name.text = _proposed;
    _proposedDevice = _freeName('Phone app');
    _deviceName.text = _proposedDevice;
    // Open from now: a request may come before the call returns.
    setState(() {
      _open = true;
      _busy = true;
      _copied = null;
      _request = null;
      _where = null;
      _phoneKey = null;
      _error = null;
      _left = _openSeconds;
    });
    try {
      await _api.openGate();
    } catch (e) {
      if (mounted) {
        setState(() => _busy = false);
        _closed(errorText(e));
      }
      return;
    }
    // Left or hidden while it was opening: the close may have gone first.
    if (!mounted || !_open) {
      await _shut();
      if (mounted) setState(() => _busy = false);
      return;
    }
    setState(() => _busy = false);
    _timer?.cancel();
    _timer = Timer.periodic(const Duration(seconds: 1), (_) {
      if (_left <= 1) {
        unawaited(_shut());
        _closed(_closedText);
      } else {
        setState(() => _left--);
      }
    });
  }

  /// A key for the app on another device, under the name shown.
  Future<void> _showPhoneKey() async {
    if (_busy || !_open) return;
    final typed = _deviceName.text.trim();
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final key = await _api.newVpnKey(typed.isEmpty ? _proposedDevice : typed);
      if (!mounted) return;
      setState(() {
        _busy = false;
        // Left, hidden or timed out meanwhile: never shown.
        if (!_open) return;
        _phoneKey = key;
        // A new key drops an earlier device's request, without a word.
        if (_request?.device != null) _request = null;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() => _busy = false);
      if (e is BridgeError && e.kind == BridgeErrorKind.notFound) {
        unawaited(_shut());
        _closed(errorText(e));
      } else {
        setState(() => _error = errorText(e));
      }
    }
  }

  Future<void> _answer(bool allow) async {
    final request = _request;
    if (request == null || _busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    String? failed;
    var gone = false;
    try {
      await _api.answerRequest(
        request.id,
        allow: allow,
        routes: allow && _routes,
        position: allow && _position,
      );
    } catch (e) {
      failed = errorText(e);
      gone = e is BridgeError && e.kind == BridgeErrorKind.notFound;
    }
    final same = _request?.id == request.id;
    // One yes for each tap on Connect. A request or a gate that has gone
    // ends it too.
    final done = (allow && failed == null) || (gone && same);
    if (done) await _shut();
    await _load();
    if (!mounted) return;
    setState(() => _busy = false);
    if (done) {
      _closed(failed);
    } else {
      setState(() {
        _error = failed;
        if (failed == null && _request?.id == request.id) {
          // A refused key never works again.
          if (request.device != null) _phoneKey = null;
          _request = null;
        }
      });
    }
  }

  /// Run a change to the list, then read it again; a failure shows.
  Future<void> _change(Future<void> Function() call) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    String? failed;
    try {
      await call();
    } catch (e) {
      failed = errorText(e);
    }
    await _load();
    if (mounted) {
      setState(() {
        _busy = false;
        _error = failed;
      });
    }
  }

  Future<void> _remove(ConnectedApp app) async {
    _confirming = true;
    final ok = await settingsConfirm(
      context,
      title: 'Remove "${app.name}"?',
      body: 'It will need your yes to connect again.',
      okLabel: 'Remove',
    );
    _confirming = false;
    if (!mounted) return;
    // Once the question is gone: still in sight?
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) setState(_shutIfHidden);
    });
    if (ok) {
      await _change(() => _api.removeConnectedApp(app.id));
    }
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final detail = sizes.rowDetail(Theme.of(context).textTheme);
    return DhruvaPage(
      key: const Key('connectedAppsPage'),
      api: _api,
      title: 'Connected apps',
      child: CustomScrollView(
        slivers: [
          SliverPadding(
            padding: EdgeInsets.all(sizes.pagePad),
            sliver: SliverToBoxAdapter(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    'AI apps you let in can read your charts and tides.',
                    style: detail,
                  ),
                  SizedBox(height: sizes.gap),
                  if (!_open)
                    Align(
                      alignment: Alignment.centerLeft,
                      child: _button(
                        key: const Key('connectAppButton'),
                        label: 'Connect an AI app',
                        onPressed: _busy ? null : _connect,
                      ),
                    )
                  else
                    ..._connecting(context),
                  if (_error != null)
                    plainNotice(context, _error!, key: const Key('appsError')),
                  SizedBox(height: sizes.sectionGap),
                  if (_damaged)
                    plainNotice(
                      context,
                      _damagedText,
                      key: const Key('appsDamaged'),
                    ),
                  for (final app in _apps) ..._app(context, app),
                  ..._overVpn(context),
                  SizedBox(height: sizes.gap),
                  Text(
                    'This keeps honest apps to what you allowed. It can\'t '
                    'stop a harmful program on this computer.',
                    style: detail,
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _button({
    required Key key,
    required String label,
    required VoidCallback? onPressed,
  }) {
    final sizes = DhruvaSizes.of(context);
    return OutlinedButton(
      key: key,
      style: OutlinedButton.styleFrom(minimumSize: sizes.dialogButton),
      onPressed: onPressed,
      child: Text(label, textAlign: TextAlign.center),
    );
  }

  List<Widget> _connecting(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final title = sizes.rowTitle(theme.textTheme);
    final detail = sizes.rowDetail(theme.textTheme);
    final request = _request;
    final taken = _apps.any((a) => a.name == _shownName);
    final where = _vpnOn ? _where : _Where.computer;
    final left =
        'Open for ${_left ~/ 60}:${(_left % 60).toString().padLeft(2, '0')}';
    return [
      Text('Connect an AI app', style: title),
      SizedBox(height: sizes.gap),
      if (request == null && where == null) ...[
        Wrap(
          spacing: sizes.gapLarge,
          runSpacing: sizes.gap,
          children: [
            _button(
              key: const Key('onComputerButton'),
              label: 'On this computer',
              onPressed: () => setState(() => _where = _Where.computer),
            ),
            _button(
              key: const Key('onDeviceButton'),
              label: 'On another device',
              onPressed: () => setState(() => _where = _Where.device),
            ),
          ],
        ),
        SizedBox(height: sizes.gap),
        Text(left, style: detail),
      ] else if (request == null && where == _Where.device) ...[
        ..._onDevice(context, left),
        ..._cancelConnect(context),
      ] else if (request == null) ...[
        Text('Add this line to your AI app:', style: detail),
        SizedBox(height: sizes.gapSmall),
        SelectableText(
          _line,
          key: const Key('appLine'),
          style: detail?.copyWith(fontFamily: 'monospace'),
        ),
        SizedBox(height: sizes.gap),
        TextField(
          key: const Key('appNameField'),
          controller: _name,
          style: title,
          decoration: const InputDecoration(labelText: 'Name'),
          // Nothing that ends the quotes, or means something in a shell.
          inputFormatters: [
            FilteringTextInputFormatter.deny(RegExp(r'["\\$`!]')),
            LengthLimitingTextInputFormatter(40),
          ],
          onChanged: (_) => setState(() => _copied = null),
        ),
        if (taken)
          Padding(
            padding: EdgeInsets.only(top: sizes.gapSmall),
            child: Text(
              'That name is already in the list. A new app needs its own.',
              style: detail,
            ),
          ),
        SizedBox(height: sizes.gap),
        Align(
          alignment: Alignment.centerLeft,
          child: _copyButton('copyLineButton', _line),
        ),
        SizedBox(height: sizes.gap),
        Text(left, style: detail),
        Text('Waiting for the app…', style: title),
        ..._cancelConnect(context),
      ] else
        PluginNotice(
          key: const Key('appRequest'),
          children: [
            // The code first, on its own: a name can say anything.
            Column(
              key: const Key('requestCode'),
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Code', style: detail),
                Text(
                  request.code,
                  style: title?.copyWith(fontWeight: FontWeight.w800),
                ),
              ],
            ),
            SizedBox(height: sizes.gap),
            // Clipped, so no letter can be drawn over the lines around it.
            // The name is at most 40 characters, on one line of its own words.
            ClipRect(
              child: Text(
                'AI app “${_inQuotes(request.name)}” wants to connect.',
                key: const Key('requestName'),
                style: title,
                maxLines: 6,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            if (request.device != null)
              Text(
                "From ${request.device}. Check it in the phone's VPN app.",
                style: detail,
              ),
            if (_apps.any((a) => a.name == request.name))
              Text('An app with this name is already let in.', style: detail),
            SizedBox(height: sizes.gap),
            Text('Charts, tides, weather', style: title),
            Text('Always', style: detail),
            PluginSwitchRow(
              switchKey: const Key('requestRoutesSwitch'),
              title: 'Routes and marks',
              detail: _routes ? 'On' : 'Off',
              value: _routes,
              onChanged: _busy ? null : (on) => setState(() => _routes = on),
            ),
            PluginSwitchRow(
              switchKey: const Key('requestPositionSwitch'),
              title: 'Boat position and tracks',
              detail: _position ? 'On' : 'Off',
              value: _position,
              onChanged: _busy ? null : (on) => setState(() => _position = on),
            ),
            Text(
              'It may send what it reads to its own service.',
              style: detail,
            ),
            SizedBox(height: sizes.gap),
            // Side by side and alike: neither answer is pushed.
            Row(
              children: [
                Expanded(
                  child: _button(
                    key: const Key('allowButton'),
                    label: 'Allow',
                    onPressed: _busy ? null : () => _answer(true),
                  ),
                ),
                SizedBox(width: sizes.gapLarge),
                Expanded(
                  child: _button(
                    key: const Key('refuseButton'),
                    label: 'Refuse',
                    onPressed: _busy ? null : () => _answer(false),
                  ),
                ),
              ],
            ),
            SizedBox(height: sizes.gap),
            Text(left, style: detail),
          ],
        ),
    ];
  }

  /// The way back: the gate closes, and a key shown for it is gone.
  List<Widget> _cancelConnect(BuildContext context) => [
    SizedBox(height: DhruvaSizes.of(context).gap),
    Align(
      alignment: Alignment.centerLeft,
      child: _button(
        key: const Key('cancelConnectButton'),
        label: 'Cancel',
        onPressed: _busy
            ? null
            : () {
                unawaited(_shut());
                _closed();
              },
      ),
    ),
  ];

  Widget _copyButton(String key, String text) => _button(
    key: Key(key),
    label: _copied == key ? 'Copied' : 'Copy',
    onPressed: () {
      unawaited(Clipboard.setData(ClipboardData(text: text)));
      setState(() => _copied = key);
    },
  );

  /// Connecting an app on another device: its name, then what to type there.
  List<Widget> _onDevice(BuildContext context, String left) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final title = sizes.rowTitle(theme.textTheme);
    final detail = sizes.rowDetail(theme.textTheme);
    final mono = detail?.copyWith(fontFamily: 'monospace');
    final key = _phoneKey;
    if (key == null) {
      final typed = _deviceName.text.trim();
      final taken = _apps.any(
        (a) => a.name == (typed.isEmpty ? _proposedDevice : typed),
      );
      return [
        TextField(
          key: const Key('phoneNameField'),
          controller: _deviceName,
          style: title,
          decoration: const InputDecoration(labelText: 'Name'),
          inputFormatters: [LengthLimitingTextInputFormatter(40)],
          onChanged: (_) => setState(() {}),
        ),
        if (taken)
          Padding(
            padding: EdgeInsets.only(top: sizes.gapSmall),
            child: Text(
              'That name is already in the list. A new app needs its own.',
              style: detail,
            ),
          ),
        SizedBox(height: sizes.gap),
        Align(
          alignment: Alignment.centerLeft,
          child: _button(
            key: const Key('showKeyButton'),
            label: 'Show the key',
            onPressed: _busy ? null : _showPhoneKey,
          ),
        ),
        SizedBox(height: sizes.gap),
        Text(left, style: detail),
      ];
    }

    Widget row(String label, String value, [String? copy]) => Padding(
      padding: EdgeInsets.only(bottom: sizes.gap),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(label, style: detail),
                SelectableText(value, style: mono),
              ],
            ),
          ),
          if (copy != null) ...[
            SizedBox(width: sizes.gap),
            _copyButton(copy, value),
          ],
        ],
      ),
    );

    final url = _vpn?.url;
    return [
      Text(
        'In the AI app on your phone, add an MCP server (Streamable HTTP):',
        style: detail,
      ),
      SizedBox(height: sizes.gap),
      // With no address yet, the lines below the list say why.
      if (url != null)
        row('Address', url, 'copyAddressButton')
      else
        row('Address', 'Not ready. See Allow over a VPN below.'),
      row('Header', 'Authorization'),
      row('Value', 'Bearer $key', 'copyValueButton'),
      Text('This key is shown once.', style: detail),
      Text(left, style: detail),
      Text('Waiting for the app…', style: title),
    ];
  }

  /// The switch, and what Dhruva's MCP server says.
  List<Widget> _overVpn(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final detail = sizes.rowDetail(theme.textTheme);
    final vpn = _vpn;
    Widget line(String text) =>
        Text(text, key: const Key('vpnStatus'), style: detail);
    return [
      PluginSwitchRow(
        switchKey: const Key('vpnSwitch'),
        title: 'Allow over a VPN',
        detail: 'Lets AI apps on your other devices ask, over your own VPN.',
        value: _vpnOn,
        onChanged: vpn == null || _vpnBusy ? null : _setVpn,
      ),
      if (vpn != null)
        switch (vpn.state) {
          VpnServerState.off =>
            _apps.any((a) => a.overVpn)
                ? Text(
                    'Apps that came over a VPN stay in the list. '
                    'Turn this on to let them in again.',
                    style: detail,
                  )
                : const SizedBox.shrink(),
          VpnServerState.starting => line('Starting…'),
          VpnServerState.noVpn => line(_noVpnText),
          VpnServerState.portInUse => line(_portText),
          VpnServerState.failed => line(_stoppedText),
          VpnServerState.listening => line(
            'On ${Uri.tryParse(vpn.url ?? '')?.host} (${vpn.device}). '
            'Works with Dhruva closed, until you restart this computer. '
            'It may stop when you log out. To be sure, turn this off.',
          ),
          VpnServerState.choose => Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              line('Which VPN is your own?'),
              SizedBox(height: sizes.gapSmall),
              Wrap(
                spacing: sizes.gapLarge,
                runSpacing: sizes.gap,
                children: [
                  for (final c in vpn.choices)
                    _button(
                      key: Key('vpnChoice_${c.device}_${c.address}'),
                      label: '${c.device}  ${c.address}',
                      onPressed: _vpnBusy ? null : () => _setVpn(true, pick: c),
                    ),
                ],
              ),
            ],
          ),
        },
      if (vpn != null && vpn.forwarded)
        plainNotice(context, _forwardedText, key: const Key('vpnForwarded')),
      if (_vpnError != null)
        plainNotice(context, _vpnError!, key: const Key('vpnError')),
      Divider(height: sizes.sectionGap),
    ];
  }

  List<Widget> _app(BuildContext context, ConnectedApp app) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final shown = AppAllow(routes: app.routes, position: app.position);
    void change(AppAllow wanted) => _change(
      () => _api.setConnectedApp(app.id, shown: shown, wanted: wanted),
    );
    return [
      Text(app.name, style: sizes.rowTitle(theme.textTheme)),
      Text(
        lastUsedText(app.lastUsedMs, DateTime.now()),
        style: sizes.rowDetail(theme.textTheme),
      ),
      if (app.overVpn)
        Text(
          _vpn != null && !_vpnOn ? 'Over a VPN, which is off' : 'Over a VPN',
          style: sizes.rowDetail(theme.textTheme),
        ),
      PluginSwitchRow(
        switchKey: Key('appRoutes_${app.id}'),
        title: 'Routes and marks',
        value: app.routes,
        onChanged: _busy
            ? null
            : (on) => change(AppAllow(routes: on, position: app.position)),
      ),
      PluginSwitchRow(
        switchKey: Key('appPosition_${app.id}'),
        title: 'Position and tracks',
        value: app.position,
        onChanged: _busy
            ? null
            : (on) => change(AppAllow(routes: app.routes, position: on)),
      ),
      for (final plugin in app.plugins) _plugin(app, plugin),
      Align(
        alignment: Alignment.centerLeft,
        child: _button(
          key: Key('removeApp_${app.id}'),
          label: 'Remove',
          onPressed: _busy ? null : () => _remove(app),
        ),
      ),
      Divider(height: sizes.sectionGap),
    ];
  }

  /// One plugin's switch for [app]. Grey while the app may not read what the
  /// plugin may remember; one that is on can still be switched off.
  Widget _plugin(ConnectedApp app, AppPlugin plugin) {
    final missing = [
      if (plugin.needs.contains('Position') && !app.position) _needPositionText,
      if (plugin.needs.contains('Routes and marks') && !app.routes)
        _needRoutesText,
    ];
    final lines = [
      ...missing,
      if (app.position && plugin.network) _tellsPositionText,
    ];
    final grey = missing.isNotEmpty;
    return PluginSwitchRow(
      switchKey: Key('appPlugin_${app.id}_${plugin.id}'),
      title: plugin.name,
      detail: lines.isEmpty ? null : lines.join('\n'),
      grey: grey,
      value: plugin.on_,
      onChanged: _busy || (grey && !plugin.on_)
          ? null
          : (on) => _change(() => _api.setAppPlugin(app.id, plugin.id, on: on)),
    );
  }
}
