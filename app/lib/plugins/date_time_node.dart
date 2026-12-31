// SPDX-License-Identifier: GPL-3.0-or-later

/// A panel's date and time. A plugin sends a moment and gets one back: every
/// day and clock time here is worked out by the app, in the zone the user's
/// times are shown in ([PanelUnits]), never in another.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/picker_with_mob.dart';
import 'panel_rows.dart';
import 'panel_units.dart';
import 'panel_widgets.dart';

const _weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
const _months = [
  'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', //
  'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec',
];

/// A time of day, as a plugin's hint writes it.
typedef _Clock = ({int hour, int minute});

/// The clock time "Pick a time" starts at when the plugin names none.
const _Clock _defaultFirst = (hour: 6, minute: 0);

/// The most day buttons.
const _mostDays = 10;

String? _hint(UiNodeDto n, String name) {
  for (final h in n.hints) {
    if (h.name == name) return h.value;
  }
  return null;
}

_Clock? _clockOf(String? text) {
  final m = RegExp(r'^(\d\d):(\d\d)$').firstMatch(text ?? '');
  if (m == null) return null;
  final hour = int.parse(m[1]!), minute = int.parse(m[2]!);
  return hour < 24 && minute < 60 ? (hour: hour, minute: minute) : null;
}

/// The calendar day [days] after [day].
DateTime _after(DateTime day, int days) =>
    DateTime.utc(day.year, day.month, day.day + days);

DateTime _dayOf(DateTime wall) => _after(wall, 0);

String _isoDay(DateTime day) =>
    '${day.year}-${day.month.toString().padLeft(2, '0')}-'
    '${day.day.toString().padLeft(2, '0')}';

/// The pickers cover what the host lets a plugin send: 1970 to 9999.
final _firstDay = DateTime(1970);
final _lastDay = DateTime(9999, 12, 31);

/// The date picker on [day], carrying the MOB button where it would cover
/// the app's. It takes and gives days only, so the device's zone plays no
/// part.
Future<DateTime?> _askDay(
  BuildContext context,
  PanelUnits units, {
  required DateTime day,
  required DateTime today,
  DateTime? first,
}) {
  DateTime plain(DateTime d) => DateTime(d.year, d.month, d.day);
  final from = first == null ? _firstDay : plain(first);
  var start = plain(day);
  if (start.isBefore(from)) start = from;
  if (start.isAfter(_lastDay)) start = _lastDay;
  // These are too big to leave MOB in its place: they carry it.
  final mob = pickerWithMob(context);
  return showDatePicker(
    context: context,
    routeSettings: mob.settings,
    builder: mob.builder,
    helpText: units.utc ? 'Select date (UTC)' : null,
    initialDate: start,
    currentDate: plain(today),
    firstDate: from,
    lastDate: _lastDay,
  );
}

Future<TimeOfDay?> _askTime(
  BuildContext context,
  PanelUnits units,
  _Clock start,
) {
  final mob = pickerWithMob(context);
  return showTimePicker(
    context: context,
    routeSettings: mob.settings,
    builder: mob.builder,
    helpText: units.utc ? 'Select time (UTC)' : null,
    initialTime: TimeOfDay(hour: start.hour, minute: start.minute),
  );
}

class DateTimeNode extends StatelessWidget {
  const DateTimeNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  /// `look` = `time`: only the time is asked, on the day already there.
  bool get _timeOnly => hasHint(node, 'look', 'time');

  Future<void> _pick(BuildContext context) async {
    final units = ctx.units;
    final now = LiveValues.clock().millisecondsSinceEpoch;
    final ms = node.utcMs;
    // A time the plugin sent that a date cannot hold starts the picker at
    // now.
    final start = units.wallTime(
      ms == null || !PanelUnits.canShow(ms) ? now : ms,
    );
    final day = _timeOnly
        ? start
        : await _askDay(context, units, day: start, today: units.wallTime(now));
    if (day == null || !context.mounted) return;
    final time = await _askTime(context, units, (
      hour: start.hour,
      minute: start.minute,
    ));
    if (time == null) return;
    ctx.act(
      node.id,
      UiActionDto(
        kind: UiActionKind.setDateTime,
        utcMs: units.toUtcMs(
          day.year,
          day.month,
          day.day,
          time.hour,
          time.minute,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    if (hasHint(node, 'look', 'when')) {
      return _WhenNode(node: node, ctx: ctx, enabled: enabled);
    }
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final ms = node.utcMs;
    final text = ms == null
        ? null
        : _timeOnly
        ? ctx.units.timeOfDay(ms)
        : ctx.units.dateTime(ms);
    final open = enabled ? () => _pick(context) : null;
    final key = Key('panelDate_${node.id}');
    if (hasHint(node, 'look', 'row')) {
      return PanelFieldRow(
        tapKey: key,
        label: node.label ?? '',
        value: text ?? 'Not set',
        onTap: open,
      );
    }
    // The button goes under the label where the two do not fit: a date with
    // "UTC" after it is wide.
    return panelPad(
      context,
      SizedBox(
        width: double.infinity,
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: sizes.gap,
          runSpacing: sizes.gapSmall,
          children: [
            Text(node.label ?? '', style: sizes.rowDetail(theme.textTheme)),
            OutlinedButton(
              key: key,
              style: OutlinedButton.styleFrom(minimumSize: sizes.rowButton),
              onPressed: open,
              child: Text(text ?? 'Set'),
            ),
          ],
        ),
      ),
    );
  }
}

/// `look` = `when`: the whole choice of a time. With the `now` hint, Now or
/// Pick a time first; then the days from today, the time and any date.
class _WhenNode extends StatefulWidget {
  const _WhenNode({
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  State<_WhenNode> createState() => _WhenNodeState();
}

class _WhenNodeState extends State<_WhenNode> {
  late DateTime _today = _todayNow();
  Timer? _tick;
  final _scroll = ScrollController();
  final _picked = GlobalKey();

  PanelUnits get _units => widget.ctx.units;

  int get _nowMs => LiveValues.clock().millisecondsSinceEpoch;

  DateTime _todayNow() => _dayOf(_units.wallTime(_nowMs));

  @override
  void initState() {
    super.initState();
    // The days move on at midnight with the panel open.
    _tick = Timer.periodic(LiveValues.ageTick, (_) {
      if (_todayNow() != _today) setState(() {});
    });
    _showPicked();
  }

  @override
  void didUpdateWidget(_WhenNode old) {
    super.didUpdateWidget(old);
    if (old.node.utcMs != widget.node.utcMs) _showPicked();
  }

  /// Scrolls the row of days to the picked one.
  void _showPicked() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final chip = _picked.currentContext?.findRenderObject();
      if (!mounted || chip == null || !_scroll.hasClients) return;
      // The row only: the panel around it stays where it is.
      _scroll.position.ensureVisible(chip, alignment: 0.5);
    });
  }

  @override
  void dispose() {
    _tick?.cancel();
    _scroll.dispose();
    super.dispose();
  }

  /// What the node's moment reads in the user's zone.
  DateTime? get _wall {
    final ms = widget.node.utcMs;
    return ms == null || !PanelUnits.canShow(ms) ? null : _units.wallTime(ms);
  }

  _Clock get _first => _clockOf(_hint(widget.node, 'first')) ?? _defaultFirst;

  /// The clock time kept over a change of day.
  _Clock get _clock {
    final w = _wall;
    return w == null ? _first : (hour: w.hour, minute: w.minute);
  }

  void _send(int utcMs) => widget.ctx.act(
    widget.node.id,
    UiActionDto(kind: UiActionKind.setDateTime, utcMs: utcMs),
  );

  void _sendAt(DateTime day, _Clock c) =>
      _send(_units.toUtcMs(day.year, day.month, day.day, c.hour, c.minute));

  /// The days from today, ten at most, none after `until`'s.
  List<DateTime> _days() {
    final until = int.tryParse(_hint(widget.node, 'until') ?? '');
    final last = until == null || !PanelUnits.canShow(until)
        ? null
        : _dayOf(_units.wallTime(until));
    return [
      for (var i = 0; i < _mostDays; i++)
        if (last == null || !_after(_today, i).isAfter(last)) _after(_today, i),
    ];
  }

  Future<void> _pickTime() async {
    final time = await _askTime(context, _units, _clock);
    if (time == null || !mounted) return;
    final w = _wall;
    _sendAt(w == null ? _todayNow() : _dayOf(w), (
      hour: time.hour,
      minute: time.minute,
    ));
  }

  Future<void> _pickDay() async {
    final today = _todayNow();
    final day = await _askDay(
      context,
      _units,
      day: _wall ?? today,
      today: today,
      first: today,
    );
    if (day == null || !mounted) return;
    _sendAt(day, _clock);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    _today = _todayNow();
    final node = widget.node;
    final enabled = widget.enabled;
    final now = _hint(node, 'now');
    final asksNow = now == 'yes' || now == 'no';
    // A plugin may leave the words out: no line and no gap then.
    final words = node.label ?? '';
    return panelPad(
      context,
      Column(
        key: Key('panelWhen_${node.id}'),
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (words.isNotEmpty)
            Text(words, style: sizes.rowDetail(theme.textTheme)),
          if (_units.utc)
            Text('Days and times are UTC', style: theme.textTheme.bodySmall),
          if (words.isNotEmpty || _units.utc) SizedBox(height: sizes.gapSmall),
          if (asksNow) _nowOrLater(context, now == 'yes'),
          if (now != 'yes') ...[
            if (asksNow) SizedBox(height: sizes.gap),
            _dayRow(context),
            SizedBox(height: sizes.gapSmall),
            Wrap(
              spacing: sizes.gap,
              runSpacing: sizes.gapSmall,
              children: [
                _field(
                  context,
                  'Time',
                  Key('panelTime_${node.id}'),
                  node.utcMs == null || _wall == null
                      ? 'Set'
                      : _units.timeOfDay(node.utcMs!),
                  enabled ? _pickTime : null,
                ),
                _field(
                  context,
                  'Any date',
                  Key('panelAnyDate_${node.id}'),
                  _wall == null ? 'Set' : _isoDay(_wall!),
                  enabled ? _pickDay : null,
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  Widget _nowOrLater(BuildContext context, bool isNow) {
    const options = ['Now', 'Pick a time'];
    final selected = isNow ? 0 : 1;
    // A press on what is picked already changes nothing.
    void pick(int i) {
      if (i == selected) return;
      if (i == 0) {
        _send(_nowMs);
      } else {
        _sendAt(_after(_todayNow(), 1), _first);
      }
    }

    final onChanged = widget.enabled ? pick : null;
    return LayoutBuilder(
      builder: (context, box) => segmentsFit(context, options, box.maxWidth)
          ? PanelSegments(
              id: widget.node.id,
              options: options,
              selected: selected,
              onChanged: onChanged,
            )
          : PanelChips(
              id: widget.node.id,
              options: options,
              selected: selected,
              onChanged: onChanged,
              keyPrefix: 'choiceSegment',
            ),
    );
  }

  /// One row of days that scrolls sideways.
  Widget _dayRow(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final days = _days();
    final wall = _wall;
    final on = wall == null ? -1 : days.indexOf(_dayOf(wall));
    return Scrollbar(
      controller: _scroll,
      thumbVisibility: true,
      child: SingleChildScrollView(
        key: Key('panelDays_${widget.node.id}'),
        controller: _scroll,
        scrollDirection: Axis.horizontal,
        // Room for the scroll bar under the buttons.
        padding: EdgeInsets.only(bottom: sizes.gap),
        child: PanelChips(
          id: widget.node.id,
          options: [
            for (final (i, d) in days.indexed)
              '${i == 0 ? 'Today' : _weekdays[d.weekday - 1]}\n'
                  '${d.day} ${_months[d.month - 1]}',
          ],
          selected: on < 0 ? null : on,
          selectedKey: _picked,
          oneLine: true,
          onChanged: widget.enabled ? (i) => _sendAt(days[i], _clock) : null,
        ),
      ),
    );
  }

  Widget _field(
    BuildContext context,
    String label,
    Key key,
    String value,
    VoidCallback? onPressed,
  ) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: theme.textTheme.bodySmall),
        SizedBox(height: sizes.shortGap),
        OutlinedButton(
          key: key,
          style: OutlinedButton.styleFrom(
            // Desktop density must not shrink the tap target.
            visualDensity: VisualDensity.standard,
            minimumSize: Size(sizes.tile * 2, sizes.button),
          ),
          onPressed: onPressed,
          child: Text(value),
        ),
      ],
    );
  }
}
