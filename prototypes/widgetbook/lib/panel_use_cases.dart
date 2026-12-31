// SPDX-License-Identifier: GPL-3.0-or-later

/// The panel over the live chart on a narrow window (`ChartPanel`), on its
/// own, over a stand-in chart. Use the Phone viewport.
library;

import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/theme.dart';
import 'package:material_ui/material_ui.dart';
import 'package:widgetbook/widgetbook.dart';

import 'look.dart';

final panelDirectories = <WidgetbookNode>[
  WidgetbookFolder(
    name: 'Layout',
    children: [
      WidgetbookComponent(
        name: 'ChartPanel',
        useCases: [
          WidgetbookUseCase(
            name: 'Three heights (knob)',
            builder: (context) {
              final height = context.knobs.object.dropdown<PanelHeight>(
                label: 'Height',
                options: PanelHeight.values,
                initialOption: PanelHeight.half,
                labelBuilder: (h) => h.name,
              );
              final look = Look.of(context);
              return MaterialApp(
                key: ValueKey(look.id),
                debugShowCheckedModeBanner: false,
                theme: look.theme,
                home: _PanelStage(height: height),
              );
            },
          ),
        ],
      ),
    ],
  ),
];

class _PanelStage extends StatefulWidget {
  const _PanelStage({required this.height});

  final PanelHeight height;

  @override
  State<_PanelStage> createState() => _PanelStageState();
}

class _PanelStageState extends State<_PanelStage> {
  final _panel = ChartPanelController();

  @override
  void initState() {
    super.initState();
    _open();
  }

  /// The knob moves the panel; a drag or a tap on the handle does too.
  @override
  void didUpdateWidget(_PanelStage old) {
    super.didUpdateWidget(old);
    if (old.height != widget.height) _panel.height = widget.height;
  }

  @override
  void dispose() {
    _panel.dispose();
    super.dispose();
  }

  void _open() {
    _panel.open<void>(
      ChartPanelEntry(
        title: 'Harbour entrance',
        summary: '2.4 nm · 071°T',
        start: widget.height,
        pinned: (context) => Padding(
          padding: EdgeInsets.all(DhruvaSizes.of(context).gap),
          child: FilledButton(onPressed: () {}, child: const Text('Go to')),
        ),
        // Long enough for half and full to differ.
        builder: (context) => Column(
          children: [
            for (var i = 1; i <= 20; i++) ListTile(title: Text('Line $i')),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final colors = Theme.of(context).colorScheme;
    return Scaffold(
      body: Stack(
        children: [
          Positioned.fill(
            child: InteractiveViewer(
              child: GridPaper(
                color: colors.outlineVariant,
                child: Center(
                  child: FilledButton.tonal(
                    onPressed: _open,
                    child: const Text('Open panel'),
                  ),
                ),
              ),
            ),
          ),
          // Where the boat's figures are: in view under a low panel.
          Positioned(
            left: 0,
            right: 0,
            bottom: MediaQuery.paddingOf(context).bottom,
            height: sizes.button,
            child: ColoredBox(
              color: colors.surfaceContainer,
              child: const Center(child: Text('SOG 5.0 kn · COG 071°T')),
            ),
          ),
          ChartPanel(controller: _panel, bars: sizes.button, onSize: (_) {}),
        ],
      ),
    );
  }
}
