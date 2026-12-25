// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../widgets/app_text.dart';
import '../widgets/dhruva_page.dart';
import 'settings_deps.dart';

const appName = 'Dhruva: Marine Navigator';
const licenceLine = 'Free software under the GNU GPL v3 or later';

/// Settings › About: the name, version, licence and the navigation notice.
class AboutPage extends StatefulWidget {
  const AboutPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  State<AboutPage> createState() => _AboutPageState();
}

class _AboutPageState extends State<AboutPage> {
  late final Future<String> _version = widget.deps.platform.version();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final heading = theme.textTheme.headlineSmall?.copyWith(
      fontWeight: FontWeight.w800,
    );
    return DhruvaPage(
      key: const Key('aboutPage'),
      api: widget.deps.api,
      title: 'About',
      child: ListView(
        padding: const EdgeInsets.all(24),
        children: [
          Text('About', key: const Key('aboutSection'), style: heading),
          const SizedBox(height: 8),
          ..._about(theme),
        ],
      ),
    );
  }

  List<Widget> _about(ThemeData theme) => [
    Text(appName, style: theme.textTheme.titleLarge),
    FutureBuilder<String>(
      future: _version,
      builder: (context, snap) => Text(
        snap.hasData ? 'Version ${snap.data}' : '',
        style: theme.textTheme.bodyLarge,
      ),
    ),
    const SizedBox(height: 8),
    Text(licenceLine, style: theme.textTheme.bodyLarge),
    const SizedBox(height: 16),
    Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        border: Border.all(color: theme.colorScheme.primary, width: 3),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(
        notForNavigation,
        style: theme.textTheme.headlineSmall?.copyWith(
          fontWeight: FontWeight.w900,
        ),
      ),
    ),
    const SizedBox(height: 24),
  ];
}
