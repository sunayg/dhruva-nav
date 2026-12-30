// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../downloads/pack_credit.dart';
import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/app_text.dart';
import '../widgets/dhruva_page.dart';
import 'settings_deps.dart';

const appName = 'Dhruva: Marine Navigator';
const licenceLine = 'Open source, under the GNU GPL v3 or later.';

/// Settings › About: the name, version, licence and the navigation notice.
class AboutPage extends StatefulWidget {
  const AboutPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  State<AboutPage> createState() => _AboutPageState();
}

class _AboutPageState extends State<AboutPage> {
  late final Future<String> _version = widget.deps.platform.version();

  /// The credits of the installed packs, or the default line. Read from the
  /// engine's own list: no network.
  late final Future<List<String>> _credits = _loadCredits();

  Future<List<String>> _loadCredits() async {
    try {
      final list = PackCredits.listOf(await widget.deps.api.installedPacks());
      return list.isEmpty ? const [defaultMapCredit] : list;
    } on BridgeError {
      return const [defaultMapCredit];
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return DhruvaPage(
      key: const Key('aboutPage'),
      api: widget.deps.api,
      title: 'About',
      child: ListView(
        padding: EdgeInsets.all(sizes.pagePad),
        children: [
          Text(
            appName,
            key: const Key('aboutSection'),
            style: theme.textTheme.titleLarge,
          ),
          FutureBuilder<String>(
            future: _version,
            builder: (context, snap) => Text(
              snap.hasData ? 'Version ${snap.data}' : '',
              style: theme.textTheme.bodyLarge,
            ),
          ),
          SizedBox(height: sizes.gap),
          Text(licenceLine, style: theme.textTheme.bodyLarge),
          SizedBox(height: sizes.sectionGap),
          Container(
            padding: EdgeInsets.all(sizes.noticePad),
            decoration: BoxDecoration(
              border: Border.all(
                color: theme.colorScheme.primary,
                width: sizes.noticeBorder,
              ),
              borderRadius: BorderRadius.circular(sizes.noticeRadius),
            ),
            child: Text(
              notForNavigation,
              style: theme.textTheme.headlineSmall?.copyWith(
                fontWeight: FontWeight.w900,
              ),
            ),
          ),
          SizedBox(height: sizes.sectionGap),
          FutureBuilder<List<String>>(
            future: _credits,
            builder: (context, snap) => Column(
              key: const Key('aboutCredits'),
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                for (final c in [
                  ...?snap.data,
                  if (snap.data?.any((c) => c.contains('OpenStreetMap')) ??
                      false)
                    osmLicenceNote,
                ])
                  Padding(
                    padding: EdgeInsets.only(bottom: sizes.gap),
                    child: Text(c, style: theme.textTheme.bodyLarge),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
