package app.waftmail.features.mailbox

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.app
import app.waftmail.system.NotificationAccess
import app.waftmail.system.SystemSettings
import app.waftmail.ui.CardShape
import app.waftmail.ui.DateText
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.OnBack
import app.waftmail.ui.OnReturn
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.Wheel
import app.waftmail.ui.WheelStrip
import app.waftmail.ui.WideButton
import app.waftmail.ui.cardColor
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters
import kotlin.math.abs
import kotlinx.coroutines.launch

/** Asks when conversations should come back to the inbox. */
@Composable
fun SnoozeSheet(threads: List<ThreadSummary>) {
    val sheet = LocalSheet.current
    var choices by remember { mutableStateOf(SnoozeChoice.all()) }
    var last by remember { mutableStateOf<Long?>(null) }
    // Set once the user wants a time of their own.
    var time by remember { mutableStateOf<LocalDateTime?>(null) }
    var access by remember { mutableStateOf(NotificationAccess.current) }
    OnReturn { access = NotificationAccess.current }
    LaunchedEffect(Unit) {
        val saved = runCatching { app.core.value("snooze.last") }.getOrNull()?.toLongOrNull() ?: return@LaunchedEffect
        if (saved - System.currentTimeMillis() > 300_000 && choices.none { abs(it.moment - saved) < 60_000 }) last = saved
    }
    fun snooze(until: Long) {
        // The sheet may have been open for a while.
        if (until <= System.currentTimeMillis()) {
            choices = SnoozeChoice.all()
            return app.toasts.show(text(R.string.this_time_has_already_passed), R.drawable.ic_error)
        }
        sheet?.close()
        app.mail.snooze(threads, until)
        // The system asks whether the app may do so. Here it is clear what for.
        app.scope.launch { NotificationAccess.ask() }
    }
    val own = time
    OnBack(own != null) { time = null }
    FittedSheet({
        SheetHeader(str(R.string.snooze_2), closeIcon = if (own == null) R.drawable.ic_close else R.drawable.ic_arrow_back, onClose = if (own == null) null else fun() { time = null })
    }) {
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp), Arrangement.spacedBy(10.dp)) {
            if (own != null) {
                TimeWheels(own) { time = it }
                WideButton(str(R.string.done_2), Modifier.fillMaxWidth().padding(top = 4.dp)) { snooze(DateText.moment(own)) }
                return@Column
            }
            Column(Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, bottom = 4.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
                Text(str(R.string.it_returns_to_the_inbox_at), size = 15.sp, color = colors.ink2, align = TextAlign.Center, isBalanced = true)
                if (access == NotificationAccess.Denied) {
                    Text(str(R.string.notifications_for_waft_are_off_in), size = 13.5.sp, color = colors.ink3, align = TextAlign.Center, isBalanced = true)
                    TextButton(str(R.string.allow_in_settings), size = 15f, onClick = SystemSettings::notifications)
                }
            }
            // Three beside each other, or all of them where there is no height for two rows.
            val each = if (LocalRoom.current.isShort && LocalRoom.current.width >= 560.dp) 6 else 3
            val tiles: List<@Composable (Modifier) -> Unit> = choices.map { choice ->
                @Composable { modifier: Modifier -> TimeTile(str(choice.name), choice.icon, choice.detail, modifier) { snooze(choice.moment) } }
            } + @Composable { modifier: Modifier ->
                TimeTile(str(R.string.pick_a_time), R.drawable.ic_event_upcoming, str(R.string.date_and_time), modifier) {
                    time = choices.firstOrNull { it.icon == R.drawable.ic_wb_sunny }?.let { DateText.at(it.moment) } ?: LocalDateTime.now().plusHours(1)
                }
            }
            for (row in tiles.chunked(each)) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    for (tile in row) tile(Modifier.weight(1f))
                    repeat(each - row.size) { Box(Modifier.weight(1f)) }
                }
            }
            last?.let { LastUsed(it) { snooze(it) } }
        }
    }
}

@Composable
private fun TimeTile(name: String, icon: Int, detail: String, modifier: Modifier, onClick: () -> Unit) {
    Column(
        modifier.pressable(corner = 24.dp, onClick = onClick).semantics(true) {}.background(cardColor, CardShape).padding(start = 6.dp, end = 6.dp, top = 15.dp, bottom = 13.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(icon, size = 26.dp, tint = colors.brand)
        Text(name, Modifier.padding(top = 8.dp), 15.5.sp, Semibold, lines = 1, autoSize = TextAutoSize.StepBased(11.sp, 15.5.sp, 0.5.sp))
        Text(detail, Modifier.padding(top = 3.dp), 13.sp, color = colors.ink3, hasEvenDigits = true, lines = 1, autoSize = TextAutoSize.StepBased(9.sp, 13.sp, 0.5.sp))
    }
}

/** The time chosen for other mail, for one that belongs with it. */
@Composable
private fun LastUsed(moment: Long, onClick: () -> Unit) {
    Row(
        Modifier.pressable(scale = 0.97f, corner = 24.dp, onClick = onClick).background(cardColor, CardShape).fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 18.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Icon(R.drawable.ic_history, size = 21.dp, tint = colors.brand)
        Text(str(R.string.same_as_last_time), Modifier.weight(1f), 15.5.sp, Semibold, lines = 1)
        Text(DateText.future(moment), size = 15.sp, color = colors.ink3, hasEvenDigits = true, lines = 1)
    }
}

/** The day, the hour and the minute on wheels. */
@Composable
fun TimeWheels(time: LocalDateTime, onChange: (LocalDateTime) -> Unit) {
    val today = remember { LocalDateTime.now().truncatedTo(ChronoUnit.DAYS) }
    val day = ChronoUnit.DAYS.between(today.toLocalDate(), time.toLocalDate()).toInt().coerceAtLeast(0)
    Box(contentAlignment = Alignment.Center) {
        WheelStrip()
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Wheel(366, day, str(R.string.date), Modifier.weight(1.9f), title = { dayName(it, today) }) { onChange(time.with(today.toLocalDate().plusDays(it.toLong()))) }
            Wheel(24, time.hour, str(R.string.hour), Modifier.weight(1f), title = { if (DateText.hasLongDay()) "%02d".format(it) else DateText.hour(it) }) { onChange(time.withHour(it)) }
            Wheel(12, time.minute / 5, str(R.string.minute), Modifier.weight(1f), title = { "%02d".format(it * 5) }) { onChange(time.withMinute(it * 5)) }
        }
    }
}

private fun dayName(at: Int, today: LocalDateTime): String = when (at) {
    0 -> text(R.string.today)
    1 -> text(R.string.tomorrow)
    else -> today.plusDays(at.toLong()).let { "${DateText.day(it.toLocalDate())} ${DateText.weekday(it.dayOfWeek)}" }
}

/** A time to come back at, named as it really is: after eight in the evening, "tonight" is tomorrow's. */
data class SnoozeChoice(val name: Int, val icon: Int, val moment: Long, /** The clock time, with the weekday where the name leaves it open. */ val detail: String) {
    companion object {
        fun all(now: LocalDateTime = LocalDateTime.now()): List<SnoozeChoice> {
            fun at(day: LocalDate, hour: Int) = day.atTime(LocalTime.of(hour, 0))
            fun choice(name: Int, icon: Int, time: LocalDateTime, withDay: Boolean = false): SnoozeChoice {
                val moment = DateText.moment(time)
                return SnoozeChoice(name, icon, moment, if (withDay) "${DateText.weekday(moment)} ${DateText.time(moment)}" else DateText.time(moment))
            }
            val today = now.toLocalDate()
            val evening = at(today, 20).let { if (it > now) it else it.plusDays(1) }
            val morning = at(today, 9).let { if (it > now) it else it.plusDays(1) }
            val saturday = at(today.with(TemporalAdjusters.nextOrSame(DayOfWeek.SATURDAY)), 10).let { if (it > now) it else it.plusWeeks(1) }
            val isThisWeek = saturday.toLocalDate() == today.with(TemporalAdjusters.nextOrSame(DayOfWeek.SATURDAY)) && today.dayOfWeek != DayOfWeek.SUNDAY
            return listOf(
                choice(R.string.in_1_hour, R.drawable.ic_timer, now.plusHours(1)),
                choice(if (evening.toLocalDate() == today) R.string.tonight else R.string.tomorrow_night, R.drawable.ic_bedtime, evening),
                choice(if (morning.toLocalDate() == today) R.string.this_morning else R.string.tomorrow_2, R.drawable.ic_wb_sunny, morning),
                choice(if (isThisWeek) R.string.this_saturday else R.string.next_saturday, R.drawable.ic_coffee, saturday, withDay = true),
                choice(R.string.next_monday, R.drawable.ic_work, at(today.with(TemporalAdjusters.next(DayOfWeek.MONDAY)), 9), withDay = true),
                // On a Sunday, tomorrow morning and next Monday are the same.
            ).distinctBy { it.moment }
        }
    }
}
