// SPDX-License-Identifier: GPL-3.0-or-later

/// The dialogs behind "Add files" on the Charts page.
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/clear_dialog.dart';

/// What the person chose to add.
enum AddFiles { folder, files, typePath }

const uninstallLine =
    'Uninstalling Dhruva deletes its copies. Keep your originals.';

/// Asks what to add. Android copies a folder or files in, and also takes a
/// USB copy into [chartsDir]; Linux reads a folder where it is.
Future<AddFiles?> askAddFiles(
  BuildContext context, {
  required bool android,
  String? chartsDir,
}) => showClearDialog<AddFiles>(
  context: context,
  builder: (dialog) {
    final sizes = DhruvaSizes.of(dialog);
    final text = Theme.of(dialog).textTheme;
    Widget row(String key, String title, String? line, AddFiles value) =>
        InkWell(
          key: Key(key),
          onTap: () => Navigator.of(dialog).pop(value),
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.tile),
            child: Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(title, style: sizes.rowTitle(text)),
                        if (line != null)
                          Text(line, style: sizes.rowDetail(text)),
                      ],
                    ),
                  ),
                  const Icon(Icons.chevron_right),
                ],
              ),
            ),
          ),
        );
    return AlertDialog(
      // Large text on a small phone.
      scrollable: true,
      title: const Text('Add files'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          row(
            android ? 'importFolderButton' : 'chooseFolderButton',
            'Folder',
            'All charts in one folder',
            AddFiles.folder,
          ),
          if (android) ...[
            row(
              'importFilesButton',
              'Files',
              'Pick one or more',
              AddFiles.files,
            ),
            const Divider(),
            Text(
              'By USB: copy charts into '
              '${chartsDir ?? 'Dhruva’s Charts folder'}. They show up here '
              'by themselves.',
              key: const Key('usbLine'),
              style: text.bodyMedium,
            ),
            SizedBox(height: sizes.gap),
            Text(
              uninstallLine,
              key: const Key('uninstallLine'),
              style: text.bodyMedium,
            ),
          ] else
            row('typePathButton', 'Type path', null, AddFiles.typePath),
        ],
      ),
      actions: [
        TextButton(
          key: const Key('addCancel'),
          style: TextButton.styleFrom(minimumSize: sizes.dialogButton),
          onPressed: () => Navigator.of(dialog).pop(),
          child: const Text('Cancel'),
        ),
      ],
    );
  },
);

/// A typed folder path, or null on Cancel. With [pickerMissing] it says the
/// system folder picker could not be opened.
Future<String?> askFolderPath(
  BuildContext context, {
  required bool pickerMissing,
}) => showClearDialog<String>(
  context: context,
  builder: (_) => _TypePathDialog(pickerMissing: pickerMissing),
);

class _TypePathDialog extends StatefulWidget {
  const _TypePathDialog({required this.pickerMissing});

  final bool pickerMissing;

  @override
  State<_TypePathDialog> createState() => _TypePathDialogState();
}

class _TypePathDialogState extends State<_TypePathDialog> {
  final _controller = TextEditingController();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _done() {
    final path = _controller.text.trim();
    if (path.isNotEmpty) Navigator.of(context).pop(path);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final button = DhruvaSizes.of(context).dialogButton;
    return AlertDialog(
      scrollable: true,
      title: const Text('Add a chart folder'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.pickerMissing) ...[
            Text(
              "The folder picker isn't available here. Type the folder "
              'path instead.',
              style: theme.textTheme.bodyLarge,
            ),
            const SizedBox(height: 16),
          ],
          TextField(
            key: const Key('folderPathField'),
            controller: _controller,
            autofocus: true,
            style: theme.textTheme.titleLarge,
            decoration: const InputDecoration(
              labelText: 'Folder path',
              border: OutlineInputBorder(),
            ),
            onSubmitted: (_) => _done(),
          ),
        ],
      ),
      actions: [
        TextButton(
          key: const Key('folderPathCancel'),
          style: TextButton.styleFrom(minimumSize: button),
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('folderPathAdd'),
          style: TextButton.styleFrom(minimumSize: button),
          onPressed: _done,
          child: const Text('Add'),
        ),
      ],
    );
  }
}
