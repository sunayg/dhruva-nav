// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_group_edit_screen.dart';

/// "All charts", then the chart groups with Rename and Delete, and
/// "New group". Tapping a group opens it in the editor.
class ChartGroupsScreen extends StatefulWidget {
  const ChartGroupsScreen({super.key, required this.api});

  final EngineApi api;

  @override
  State<ChartGroupsScreen> createState() => _ChartGroupsScreenState();
}

class _ChartGroupsScreenState extends State<ChartGroupsScreen> {
  List<ChartGroupDto> _groups = const [];
  List<ChartGroupDto> _autoGroups = const [];
  bool _autoOn = true;
  String? _error;

  EngineApi get _api => widget.api;

  @override
  void initState() {
    super.initState();
    _reload();
  }

  void _reload() {
    try {
      _groups = _api.listChartGroups();
      _autoOn = _api.autoChartGroupsOn();
      _autoGroups = _autoOn ? _api.listAutoChartGroups() : const [];
      _error = null;
    } catch (e) {
      _error = 'Could not read the chart groups: ${errorText(e)}';
    }
  }

  /// Saves [make] of the typed name; the engine's error, if any, in words.
  String? _save(ChartGroupDto Function(String name) make, String name) {
    try {
      _api.saveChartGroup(make(name));
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  Future<void> _new() async {
    final id = _api.newChartGroupId();
    final saved = await askGroupName(
      context,
      title: 'New group',
      initial: '',
      save: (name) => _save(
        (n) => ChartGroupDto(id: id, name: n, elements: const []),
        name,
      ),
    );
    if (!saved || !mounted) return;
    setState(_reload);
    final group = _groups.where((g) => g.id == id).firstOrNull;
    if (group != null) await _edit(group);
  }

  Future<void> _rename(ChartGroupDto g) async {
    final saved = await askGroupName(
      context,
      title: 'Rename group',
      initial: g.name,
      save: (name) => _save(
        (n) => ChartGroupDto(id: g.id, name: n, elements: g.elements),
        name,
      ),
    );
    if (saved && mounted) setState(_reload);
  }

  Future<void> _delete(ChartGroupDto g) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete group ${g.name}?',
      body: 'The charts themselves are not deleted.',
    );
    if (!ok || !mounted) return;
    setState(() {
      try {
        _api.deleteChartGroup(g.id);
        _reload();
      } catch (e) {
        _error = errorText(e);
      }
    });
  }

  void _setAuto(bool on) {
    setState(() {
      try {
        _api.setAutoChartGroupsOn(on);
        _reload();
      } catch (e) {
        _error = errorText(e);
      }
    });
  }

  void _copy(ChartGroupDto g) {
    final messenger = ScaffoldMessenger.of(context);
    String message;
    try {
      final copy = _api.copyAutoChartGroup(g.id);
      message = 'Copied to my groups as ${copy.name}';
    } catch (e) {
      message = errorText(e);
    }
    setState(_reload);
    messenger
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _edit(ChartGroupDto g) async {
    await Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => ChartGroupEditScreen(api: _api, group: g),
      ),
    );
    if (mounted) setState(_reload);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final sizes = DhruvaSizes.of(context);
    return DhruvaPage(
      api: _api,
      title: 'Chart groups',
      child: ListView(
        padding: const EdgeInsets.all(12),
        children: [
          SizedBox(
            height: sizes.button,
            child: FilledButton.icon(
              key: const Key('newGroupButton'),
              onPressed: _new,
              icon: const Icon(Icons.add),
              label: const Text('New group'),
            ),
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.all(12),
              child: Text(_error!, style: text.titleMedium),
            ),
          const SizedBox(height: 8),
          ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.tile),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('All charts', style: sizes.rowTitle(text)),
                  Text(
                    'Every chart in the chart folders. Not editable.',
                    style: sizes.rowDetail(text),
                  ),
                ],
              ),
            ),
          ),
          for (final g in _groups) ...[
            const Divider(height: 1),
            InkWell(
              key: Key('editGroup_${g.id}'),
              onTap: () => _edit(g),
              child: ConstrainedBox(
                constraints: BoxConstraints(minHeight: sizes.tile),
                child: Padding(
                  padding: const EdgeInsets.only(left: 12),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(g.name, style: sizes.rowTitle(text)),
                      ),
                      IconButton(
                        key: Key('renameGroup_${g.id}'),
                        tooltip: 'Rename',
                        constraints: BoxConstraints.tightFor(
                          width: sizes.button,
                          height: sizes.button,
                        ),
                        onPressed: () => _rename(g),
                        icon: const Icon(Icons.edit),
                      ),
                      IconButton(
                        key: Key('deleteGroup_${g.id}'),
                        tooltip: 'Delete',
                        constraints: BoxConstraints.tightFor(
                          width: sizes.button,
                          height: sizes.button,
                        ),
                        onPressed: () => _delete(g),
                        icon: const Icon(Icons.delete),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ],
          const Divider(height: 1),
          MergeSemantics(
            child: InkWell(
              key: const Key('autoGroupsSwitch'),
              onTap: () => _setAuto(!_autoOn),
              child: ConstrainedBox(
                constraints: BoxConstraints(minHeight: sizes.tile),
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Make a group for each chart folder',
                          style: sizes.rowTitle(text),
                        ),
                      ),
                      const SizedBox(width: 16),
                      // Linux's tighter visual density would leave the
                      // switch under the floor.
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          minWidth: sizes.button,
                          minHeight: sizes.button,
                        ),
                        child: Switch(value: _autoOn, onChanged: _setAuto),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
          if (_autoOn && _autoGroups.isNotEmpty) ...[
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 8, 12, 4),
              child: Text('From chart folders', style: text.titleMedium),
            ),
            for (final g in _autoGroups) ...[
              const Divider(height: 1),
              ConstrainedBox(
                constraints: BoxConstraints(minHeight: sizes.tile),
                child: Padding(
                  padding: const EdgeInsets.only(left: 12),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(g.name, style: sizes.rowTitle(text)),
                      ),
                      TextButton(
                        key: Key('copyAutoGroup_${g.id}'),
                        style: TextButton.styleFrom(
                          minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                        ),
                        onPressed: () => _copy(g),
                        child: const Text('Copy to my groups'),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ],
        ],
      ),
    );
  }
}

/// Asks for a group name and calls [save] with it, which returns the
/// engine's error or null. An error shows under the field and the dialog
/// stays open. True once saved.
Future<bool> askGroupName(
  BuildContext context, {
  required String title,
  required String initial,
  required String? Function(String name) save,
}) async =>
    await showDialog<bool>(
      context: context,
      builder: (_) =>
          _GroupNameDialog(title: title, initial: initial, save: save),
    ) ??
    false;

/// Owns its text controller, so it is disposed with the dialog.
class _GroupNameDialog extends StatefulWidget {
  const _GroupNameDialog({
    required this.title,
    required this.initial,
    required this.save,
  });

  final String title;
  final String initial;
  final String? Function(String name) save;

  @override
  State<_GroupNameDialog> createState() => _GroupNameDialogState();
}

class _GroupNameDialogState extends State<_GroupNameDialog> {
  late final _controller = TextEditingController(text: widget.initial);
  String? _error;

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _ok() {
    final error = widget.save(_controller.text);
    if (error == null) {
      Navigator.of(context).pop(true);
    } else {
      setState(() => _error = error);
    }
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(widget.title),
    content: TextField(
      key: const Key('nameField'),
      controller: _controller,
      autofocus: true,
      style: Theme.of(context).textTheme.titleLarge,
      decoration: InputDecoration(labelText: 'Name', errorText: _error),
      onSubmitted: (_) => _ok(),
    ),
    actions: [
      TextButton(
        key: const Key('cancelButton'),
        style: TextButton.styleFrom(
          minimumSize: DhruvaSizes.of(context).dialogButton,
        ),
        onPressed: () => Navigator.of(context).pop(false),
        child: const Text('Cancel'),
      ),
      TextButton(
        key: const Key('okButton'),
        style: TextButton.styleFrom(
          minimumSize: DhruvaSizes.of(context).dialogButton,
        ),
        onPressed: _ok,
        child: const Text('OK'),
      ),
    ],
  );
}
