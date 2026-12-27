package app.waftmail.features.reader

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.AiSecurityReview
import app.waftmail.core.CoreText
import app.waftmail.core.MessageDetail
import app.waftmail.core.SecurityAnalysis
import app.waftmail.core.SenderDomainAuth
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.ui.BlankState
import app.waftmail.ui.Bold
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellIcon
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.sheetBottom
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

/** How trustworthy a message is, and why. */
@Composable
fun SecuritySheet(message: MessageDetail) {
    val sheet = LocalSheet.current
    var report by remember { mutableStateOf(message.securityAnalysis?.let { SecurityReport(it) }) }
    var problem by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(attempt) {
        problem = null
        try {
            check(message, report?.auth) { report = it }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            if (report == null) problem = error.message.orEmpty()
        }
    }
    Column(Modifier.fillMaxSize()) {
        SheetHeader(str(R.string.sender_security_check))
        val shown = report
        val reason = problem
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            when {
                shown != null -> Report(shown, message) { report = shown.copy(analysis = it) }
                reason != null -> {
                    BlankState(str(R.string.the_check_didnt_work_this_time), reason, isSmall = true)
                    WideButton(str(R.string.try_again), Modifier, ButtonKind.Soft) { attempt += 1 }
                }
                else -> Box(Modifier.padding(top = 150.dp)) { Spinner(30.dp) }
            }
        }
        if (shown != null && shown.risk != SecurityReport.Risk.Safe && !message.isSpam) {
            SheetFooter {
                WideButton(str(R.string.move_to_spam), kind = ButtonKind.Destructive) {
                    sheet?.close()
                    app.mail.spam(message)
                }
            }
        }
        Box(Modifier.sheetBottom())
    }
}

private suspend fun check(message: MessageDetail, known: SenderDomainAuth?, show: (SecurityReport) -> Unit) {
    val first = app.core.analyzeSecurity(message.id)
    var report = SecurityReport(first, known)
    show(report)
    // The sender's proof is in the original message, the facts of a doubtful domain on the web.
    try {
        report = report.copy(auth = app.core.verifySender(message.id))
        show(report)
    } catch (error: CancellationException) {
        throw error
    } catch (_: Exception) {
    }
    if (report.risk == SecurityReport.Risk.Safe) return
    val fresh = app.core.analyzeSecurity(message.id, refresh = true)
    show(report.copy(analysis = fresh.copy(aiReview = fresh.aiReview ?: first.aiReview)))
}

@Composable
private fun Report(report: SecurityReport, message: MessageDetail, onReview: (SecurityAnalysis) -> Unit) {
    val color = report.risk.color()
    val analysis = report.analysis
    RiskGauge(analysis.score, color)
    Text(str(report.risk.title), Modifier.padding(top = 12.dp).semantics { heading() }, 22.sp, Bold, color)
    Text(
        report.advice, Modifier.padding(start = 32.dp, end = 32.dp, top = 5.dp, bottom = 20.dp), 15.sp, color = colors.ink2, lineSpacing = 3f, align = TextAlign.Center,
        isBalanced = true,
    )
    if (report.findings.isNotEmpty()) {
        CellGroup(str(R.string.what_was_found)) {
            for (finding in report.findings) {
                Cell(
                    CoreText.localized(finding.title), SecurityReport.detail(finding),
                    icon = { CellIcon(R.drawable.ic_error, if (finding.severity == "danger") colors.danger else colors.amber) },
                )
            }
        }
    }
    Facts(report)
    val trackers = message.trackerCount
    CellGroup {
        Cell(
            str(R.string.privacy_tracking),
            when {
                trackers == 0 -> str(R.string.no_tracking_pixels_in_this_message)
                app.settings.blockTrackers -> plural(R.plurals.tracking_pixels_blocked, trackers, trackers)
                else -> plural(R.plurals.tracking_pixels_not_blocked, trackers, trackers)
            },
            trailing = { Icon(R.drawable.ic_verified_user, size = 24.dp, tint = colors.positive) },
        )
    }
    if (app.aiEnabled || analysis.aiReview != null) AiReview(message.id, analysis.aiReview, onReview)
}

@Composable
private fun Facts(report: SecurityReport) = Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(7.dp)) {
    Text(str(R.string.sender_domain, report.analysis.domainHealth.domain), Modifier.padding(horizontal = 16.dp).semantics { heading() }, 13.sp, Semibold, colors.ink2)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (fact in report.facts) {
            Column(
                Modifier.weight(1f).background(colors.sheetCard, RoundedCornerShape(20.dp)).padding(vertical = 12.dp).semantics(mergeDescendants = true) {},
                Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally,
            ) {
                when (fact.isGood) {
                    true -> Icon(R.drawable.ic_check_circle, size = 24.dp, tint = colors.positive)
                    false -> Icon(R.drawable.ic_cancel, size = 24.dp, tint = colors.danger)
                    null -> Icon(R.drawable.ic_help, size = 24.dp, tint = colors.ink3)
                }
                Text(fact.name, size = 15.sp, weight = Bold)
                Text(str(fact.value), size = 13.sp, color = colors.ink3)
            }
        }
    }
}

/** The score on a half circle. */
@Composable
private fun RiskGauge(score: Int, color: Color) {
    val shown = rememberSlide()
    LaunchedEffect(score) {
        if (shown.value == 0f) delay(150)
        shown.go(score / 100f, spec = Motion.spring(0.7, 1f))
    }
    val ground = colors.wash2
    Box(
        Modifier.padding(top = 2.dp).size(190.dp, 111.dp).drawBehind {
            // Drawn on a field of 120 × 70.
            val unit = size.width / 120
            val box = Offset(12 * unit, 14 * unit) to Size(96 * unit, 96 * unit)
            val stroke = Stroke(9 * unit, cap = StrokeCap.Round)
            drawArc(ground, 180f, 180f, false, box.first, box.second, style = stroke)
            if (shown.value > 0f) drawArc(color, 180f, 180f * shown.value, false, box.first, box.second, style = stroke)
        }.semantics(mergeDescendants = true) {},
        Alignment.BottomCenter,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text("$score", size = 42.sp, weight = Bold, hasEvenDigits = true)
            Text(str(R.string.risk_score_100), Modifier.padding(bottom = 2.dp), 12.5.sp, color = colors.ink3)
        }
    }
}

/** A second opinion of the AI service. The risk itself is always judged on the phone. */
@Composable
private fun AiReview(messageId: String, review: AiSecurityReview?, onReview: (SecurityAnalysis) -> Unit) {
    var isAsking by remember { mutableStateOf(false) }
    fun run() = app.attempt {
        isAsking = true
        try {
            onReview(app.core.analyzeSecurity(messageId, refresh = true, useAi = true, language = text(R.string.language)))
            Haptic.success()
        } finally {
            isAsking = false
        }
    }
    // Only one written in the interface's language.
    val note = review?.takeIf { it.language == str(R.string.language) }?.note
    CellGroup(footer = str(R.string.only_the_sender_and_link_domains)) {
        AnimatedContent(note, Modifier.animateContentSize(Motion.standard()), { fadeIn(Motion.standard()) togetherWith fadeOut(Motion.quick()) }) { words ->
            if (words != null) {
                Row(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), Arrangement.spacedBy(12.dp)) {
                    CellIcon(R.drawable.ic_auto_awesome)
                    Text(words, Modifier.weight(1f), 16.sp, lineSpacing = 4f)
                }
            } else {
                Cell(
                    if (isAsking) str(R.string.reviewing) else str(R.string.get_a_second_opinion_from_ai), color = colors.brandText, isEnabled = !isAsking,
                    icon = { if (isAsking) Box(Modifier.width(30.dp).height(24.dp), Alignment.Center) { Spinner() } else CellIcon(R.drawable.ic_auto_awesome) },
                    onClick = { ask(::run) },
                )
            }
        }
    }
}

private fun ask(run: () -> Unit) {
    app.attempt {
        val config = app.core.aiConfig()
        if (ReviewConsent.isGiven(config)) return@attempt run()
        app.toasts.ask(
            Question(
                text(R.string.use_redacted_excerpts_for_ai_review), text(R.string.this_sends_the_sender_and_link), text(R.string.start_review),
            ) {
                app.attempt {
                    ReviewConsent.give(config)
                    run()
                }
            },
        )
    }
}
