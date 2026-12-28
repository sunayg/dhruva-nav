// SPDX-License-Identifier: GPL-3.0-or-later

/// Settings → Connected apps: the AI apps a person let in, what each may
/// use, and the one place where a new one gets that yes. The gate is open
/// only while this page is in sight inside Dhruva, with no alarm over it.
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
  bool _copied = false;

  @override
  void initState() {
    super.initState();
    _sub = _api.gateEvents().listen(_onGate);
    _load();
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
    if (shown || !_open) return;
    _timer?.cancel();
    _open = false;
    _request = null;
    _error = null;
    unawaited(_shut());
  }

  @override
  void dispose() {
    _sub?.cancel();
    _timer?.cancel();
    if (_open) unawaited(_shut());
    _name.dispose();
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

  Future<void> _shut() async {
    try {
      await _api.closeGate();
    } catch (e) {
      debugPrint('Dhruva: the gate did not close: $e');
    }
  }

  /// Back to the "Connect an AI app" button.
  void _closed([String? why]) {
    _timer?.cancel();
    setState(() {
      _open = false;
      _request = null;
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

  String _freeName() {
    final taken = {for (final a in _apps) a.name};
    var name = 'AI app';
    for (var n = 2; taken.contains(name); n++) {
      name = 'AI app $n';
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

  Future<void> _connect() async {
    if (_busy || _open || FullScreenAlarmScope.upOf(context)) return;
    _proposed = _freeName();
    _name.text = _proposed;
    // Open from now: a request may come before the call returns.
    setState(() {
      _open = true;
      _busy = true;
      _copied = false;
      _request = null;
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
        if (failed == null && _request?.id == request.id) _request = null;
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
    final left =
        'Open for ${_left ~/ 60}:${(_left % 60).toString().padLeft(2, '0')}';
    return [
      Text('Connect an AI app', style: title),
      SizedBox(height: sizes.gap),
      if (request == null) ...[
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
          onChanged: (_) => setState(() => _copied = false),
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
            key: const Key('copyLineButton'),
            label: _copied ? 'Copied' : 'Copy',
            onPressed: () {
              unawaited(Clipboard.setData(ClipboardData(text: _line)));
              setState(() => _copied = true);
            },
          ),
        ),
        SizedBox(height: sizes.gap),
        Text(left, style: detail),
        Text('Waiting for the app…', style: title),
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
            ClipRect(
              child: Text(
                request.name,
                key: const Key('requestName'),
                style: title,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            Text('wants to connect.', style: title),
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
}
