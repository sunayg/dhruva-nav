// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/clear_dialog.dart';

/// Asks for a folder's new name, starting from [name]; pops with it (blank
/// for the folder's own name again), or null on Cancel.
Future<String?> askFolderName(BuildContext context, String name) =>
    showClearDialog<String>(
      context: context,
      builder: (context) => _RenameDialog(name: name),
    );

class _RenameDialog extends StatefulWidget {
  const _RenameDialog({required this.name});

  final String name;

  @override
  State<_RenameDialog> createState() => _RenameDialogState();
}

class _RenameDialogState extends State<_RenameDialog> {
  late final _controller = TextEditingController(text: widget.name);

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final style = TextButton.styleFrom(
      minimumSize: Size(sizes.buttonMinWidth, sizes.button),
    );
    return AlertDialog(
      // Large text on a phone with the keyboard up.
      scrollable: true,
      title: const Text('Rename folder'),
      content: TextField(
        key: const Key('folderNameField'),
        controller: _controller,
        autofocus: true,
        decoration: const InputDecoration(labelText: 'Name'),
        onSubmitted: (v) => Navigator.of(context).pop(v),
      ),
      actions: [
        TextButton(
          style: style,
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('folderNameSave'),
          style: style,
          onPressed: () => Navigator.of(context).pop(_controller.text),
          child: const Text('Save'),
        ),
      ],
    );
  }
}
