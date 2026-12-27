package app.waftmail.ui

import android.text.format.DateFormat
import app.waftmail.R
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

/** Times as the lists and the reader write them, in the interface language. Moments are milliseconds since 1970. */
object DateText {
    private class Formats(val locale: Locale, val hasLongDay: Boolean) {
        private fun of(skeleton: String) = DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(locale, skeleton), locale)
        val time = of(if (hasLongDay) "Hm" else "hm")
        val day = of("MMMd")
        val dayAndYear = of("yMMMd")
        val weekday = of("EEE")
        val fullDay = of("MMMdEEEE")
        val month = of("yMMMM")
        val hour = of(if (hasLongDay) "H" else "h")
        val exact = of(if (hasLongDay) "yMMMMdEEEEHm" else "yMMMMdEEEEhm")
    }

    /** Asks whether the clock of the phone goes to 24. */
    lateinit var hasLongDay: () -> Boolean
    private var known: Formats? = null

    private val formats: Formats
        get() {
            val locale = Words.resources.configuration.locales[0]
            val hasLongDay = hasLongDay()
            return known?.takeIf { it.locale == locale && it.hasLongDay == hasLongDay } ?: Formats(locale, hasLongDay).also { known = it }
        }

    /** In a list: the time today, "yesterday", the weekday this week, else the date. */
    fun short(moment: Long, now: Long = System.currentTimeMillis()): String = when (days(moment, now)) {
        0L -> time(moment)
        1L -> text(R.string.yesterday)
        in 2..6 -> weekday(moment)
        else -> day(moment, now)
    }

    /** Above a message: the day and the time. */
    fun full(moment: Long, now: Long = System.currentTimeMillis()): String {
        val day = when (days(moment, now)) {
            0L -> text(R.string.today)
            1L -> text(R.string.yesterday)
            else -> "${day(moment, now)} ${weekday(moment)}"
        }
        return "$day ${time(moment)}"
    }

    /** Of something yet to come: "tonight 20:00", "tomorrow 09:00". */
    fun future(moment: Long, now: Long = System.currentTimeMillis()): String {
        val days = days(now, moment)
        val day = when {
            days < 1 -> if (at(moment).hour >= 18) text(R.string.tonight) else text(R.string.today)
            days == 1L -> text(R.string.tomorrow)
            days < 7 -> weekday(moment)
            else -> day(moment, now)
        }
        return "$day ${time(moment)}"
    }

    /** The heading a conversation stands under in a list. */
    fun group(moment: Long, now: Long = System.currentTimeMillis()): String {
        val days = days(moment, now)
        return when {
            days < 1 -> text(R.string.today)
            days == 1L -> text(R.string.yesterday)
            days < 7 -> text(R.string.last_7_days)
            else -> text(R.string.earlier)
        }
    }

    fun time(moment: Long): String = formats.time.format(at(moment))
    /** Only the hour, as the clock of the phone says it. */
    fun hour(hour: Int): String = formats.hour.format(LocalDateTime.of(2000, 1, 1, hour, 0))
    fun weekday(moment: Long): String = formats.weekday.format(at(moment))
    fun weekday(day: DayOfWeek): String = formats.weekday.format(day)

    /** The date, with the year when it is not this one. */
    fun day(moment: Long, now: Long = System.currentTimeMillis()): String {
        val date = at(moment)
        return (if (date.year == at(now).year) formats.day else formats.dayAndYear).format(date)
    }

    fun day(date: LocalDate): String = (if (date.year == LocalDate.now().year) formats.day else formats.dayAndYear).format(date)

    /** All there is to say, for outside the app: it has to mean the same years later. */
    fun exact(moment: Long): String = formats.exact.format(at(moment))
    fun fullDay(date: LocalDate): String = formats.fullDay.format(date)
    fun month(date: LocalDate): String = formats.month.format(date)

    /** Whole calendar days between two moments. */
    fun days(from: Long, to: Long): Long = ChronoUnit.DAYS.between(at(from).toLocalDate(), at(to).toLocalDate())

    fun at(moment: Long): LocalDateTime = LocalDateTime.ofInstant(Instant.ofEpochMilli(moment), ZoneId.systemDefault())
    fun moment(time: LocalDateTime): Long = time.atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
}
