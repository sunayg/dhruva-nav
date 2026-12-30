// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/quiet_row.dart' show MainButton;
import 'chart_group_edit_screen.dart';

/// The chart groups with Rename and Delete, "New group" and the folder
/// groups. Tapping a group opens it in the editor.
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
    unawaited(_reload());
  }

  /// Reads the groups off the UI isolate; the list shown stays as it is
  /// until the new one arrives.
  Future<void> _reload() async {
    List<ChartGroupDto> groups = _groups;
    List<ChartGroupDto> auto = _autoGroups;
    bool autoOn = _autoOn;
    String? error;
    try {
      groups = await _api.listChartGroups();
      autoOn = _api.autoChartGroupsOn();
      auto = autoOn ? _api.listAutoChartGroups() : const [];
    } catch (e) {
      error = 'Could not read the chart groups: ${errorText(e)}';
    }
    if (!mounted) return;
    setState(() {
      _groups = groups;
      _autoOn = autoOn;
      _autoGroups = auto;
      _error = error;
    });
  }

  /// Saves [make] of the typed name; the engine's error, if any, in words.
  Future<String?> _save(
    ChartGroupDto Function(String name) make,
    String name,
  ) async {
    try {
      await _api.saveChartGroup(make(name));
      return null;
    } catch (e) {
      return actionErrorText(_api, e);
    }
  }

  Future<void> _new() async {
    final id = _api.newChartGroupId();
    final saved = await askGroupName(
      context,
      title: 'New group',
      initial: '',
      okLabel: 'Create',
      hint: 'Name, like Summer trip',
      save: (name) => _save(
        (n) => ChartGroupDto(id: id, name: n, elements: const []),
        name,
      ),
    );
    if (!saved || !mounted) return;
    await _reload();
    if (!mounted) return;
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
    if (saved && mounted) await _reload();
  }

  Future<void> _delete(ChartGroupDto g) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete group ${g.name}?',
      body: 'The charts themselves are not deleted.',
    );
    if (!ok || !mounted) return;
    try {
      await _api.deleteChartGroup(g.id);
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
      return;
    }
    await _reload();
  }

  Future<void> _setAuto(bool on) async {
    try {
      await _api.setAutoChartGroupsOn(on);
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
      return;
    }
    await _reload();
  }

  Future<void> _copy(ChartGroupDto g) async {
    final messenger = ScaffoldMessenger.of(context);
    String message;
    try {
      final copy = await _api.copyAutoChartGroup(g.id);
      message = 'Copied to my groups as ${copy.name}';
    } catch (e) {
      message = actionErrorText(_api, e);
    }
    if (!mounted) return;
    unawaited(_reload());
    messenger
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _edit(ChartGroupDto g) async {
    await openPlace<void>(
      context,
      (_) => ChartGroupEditScreen(api: _api, group: g),
    );
    if (mounted) await _reload();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final sizes = DhruvaSizes.of(context);
    return DhruvaPage(
      api: _api,
      title: 'Groups',
      child: ListView(
        padding: const EdgeInsets.all(12),
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Text(
              'A group shows only some of your charts, for one trip or area.',
              style: text.bodyLarge,
            ),
          ),
          SizedBox(height: sizes.gap),
          SizedBox(
            height: sizes.button,
            child: MainButton(
              key: const Key('newGroupButton'),
              minimumSize: Size(sizes.buttonMinWidth, sizes.button),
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
                        child: Padding(
                          padding: const EdgeInsets.symmetric(vertical: 8),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                'Folder groups',
                                style: sizes.rowTitle(text),
                              ),
                              Text(
                                'Also make a group for each folder',
                                style: sizes.rowDetail(text),
                              ),
                            ],
                          ),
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
                        child: const Text('Copy'),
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
  required Future<String?> Function(String name) save,
  String okLabel = 'OK',
  String? hint,
}) async =>
    await showClearDialog<bool>(
      context: context,
      builder: (_) => _GroupNameDialog(
        title: title,
        initial: initial,
        save: save,
        okLabel: okLabel,
        hint: hint,
      ),
    ) ??
    false;

/// Owns its text controller, so it is disposed with the dialog.
class _GroupNameDialog extends StatefulWidget {
  const _GroupNameDialog({
    required this.title,
    required this.initial,
    required this.save,
    required this.okLabel,
    this.hint,
  });

  final String title;
  final String initial;
  final Future<String?> Function(String name) save;
  final String okLabel;
  final String? hint;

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

  bool _saving = false;

  Future<void> _ok() async {
    if (_saving) return;
    _saving = true;
    final error = await widget.save(_controller.text);
    _saving = false;
    if (!mounted) return;
    if (error == null) {
      Navigator.of(context).pop(true);
    } else {
      setState(() => _error = error);
    }
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    scrollable: true,
    title: Text(widget.title),
    content: TextField(
      key: const Key('nameField'),
      controller: _controller,
      autofocus: true,
      style: Theme.of(context).textTheme.titleLarge,
      decoration: InputDecoration(
        labelText: 'Name',
        hintText: widget.hint,
        errorText: _error,
      ),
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
        child: Text(widget.okLabel),
      ),
    ],
  );
}
