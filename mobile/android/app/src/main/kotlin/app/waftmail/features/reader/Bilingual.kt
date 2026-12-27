package app.waftmail.features.reader

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.mail.Languages
import app.waftmail.mail.MailBodyView
import app.waftmail.mail.MailTranslation
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.ui.Bold
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.Fold
import app.waftmail.ui.Gap
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Motion
import app.waftmail.ui.PageBar
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Segments
import app.waftmail.ui.Selectable
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.orNoSubject
import app.waftmail.ui.outOfReach
import app.waftmail.ui.str
import app.waftmail.ui.underBars
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * A message twice: as it was written, and translated. However much longer one language is than the other,
 * each paragraph stands beside its translation.
 */
@Stable
private class BilingualPair(val translation: MailTranslation) {
    val original = translation.mail.pageBeside()
    val translated = translation.mail.pageBeside()

    /** Both are drawn, and level with each other. */
    var isReady by mutableStateOf(false)
        private set

    /** The page the translation was put on; another one is drawn when the appearance changes. */
    private var filled = 0

    /** All that moves the paragraphs on either page. */
    val shape: List<Any> get() = listOf(original.height, translated.height, original.pages, translated.pages, translated.changes)

    /** Puts the translation on its page, as far as it has come, and the paragraphs of both at the same heights. */
    suspend fun settle() {
        if (original.pages == 0 || translated.pages == 0) return
        if (filled != translated.pages) {
            filled = translated.pages
            translation.show(translated)
        }
        // A designed mail stays as it was designed.
        if (!original.isSheet && !translated.isSheet) original.level(translated.level(original.tops()))
        isReady = true
    }
}

/**
 * Where the two pages lie: beside each other with the fold of the display between them, or one in the place
 * of the other where there is no room for both.
 */
private class BilingualPlan(width: Dp, folds: List<Fold>) {
    class Column(val x: Dp, val width: Dp)

    val original: Column
    val translated: Column
    val isPair = width >= 600.dp

    init {
        if (isPair) {
            val crease = folds.firstOrNull { it.isUpright && it.start > 240.dp && width - it.end > 240.dp }
            val middle = if (crease == null) width / 2 else (crease.start + crease.end) / 2
            val gap = if (crease != null) crease.end - crease.start + 32.dp else if (width < 900.dp) 40.dp else 56.dp
            val each = minOf(minOf(middle, width - middle) - gap / 2 - 24.dp, WIDEST)
            original = Column(middle - gap / 2 - each, each)
            translated = Column(middle + gap / 2, each)
        } else {
            val each = minOf(width - 40.dp, WIDEST)
            original = Column((width - each) / 2, each)
            translated = original
        }
    }

    private companion object {
        /** Longer lines are hard to follow. */
        val WIDEST = 620.dp
    }
}

/**
 * 双语对照: a message as it was written on the left page, its translation on the right one. Where there is
 * room for only one, as on a display that is folded up, the reader goes from one to the other.
 */
@Composable
fun BilingualPage(ref: ThreadRef, messageId: String) {
    val sheet = LocalSheet.current
    fun close() = sheet?.close() ?: Unit
    // The conversation is the one of the page below. Its letter stays translated, if it was not yet.
    val conversation = remember { Reading.of(ref).conversation }
    val isLoading = conversation.phase == Conversation.Phase.Loading
    val pair = remember(isLoading) { conversation.messages.firstOrNull { it.id == messageId }?.let { BilingualPair(conversation.translation(it)) } }
    // After Android had ended the app, it is not there yet.
    if (pair == null) return LaunchedEffect(isLoading) { if (isLoading) conversation.load() else close() }
    LaunchedEffect(pair) { pair.translation.translate() }
    LaunchedEffect(pair.shape) { pair.settle() }
    // Which one is in view where there is only room for one.
    var showsOriginal by remember { mutableStateOf(false) }
    // One of them takes its time: what is there is shown.
    var isLate by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(700)
        isLate = true
    }
    val room = LocalRoom.current
    val folds = LocalFolds.current
    val plan = remember(room.width, folds) { BilingualPlan(room.width, folds) }
    val scroll = rememberScrollState()
    val shown = animateFloatAsState(if (pair.isReady || isLate) 1f else 0f, Motion.quick())
    val message = pair.translation.mail.message
    val both = Both(plan, showsOriginal)
    Box(Modifier.fillMaxSize().background(colors.paper)) {
        // One page that scrolls has both of them: nothing has to be kept in step.
        Column(Modifier.underBars().fillMaxSize().verticalScroll(scroll).padding(bottom = room.bottom + 40.dp)) {
            Gap(room.barBottom + 4.dp)
            both.Beside({ Label(str(R.string.original, Languages.name(pair.translation.language).orEmpty())) }, { TranslatedLabel(pair.translation, ::close) })
            Gap(4.dp)
            both.Beside({ Title(message.subject.orNoSubject) }, { TranslatedTitle(pair.translation, message.subject.orNoSubject) })
            Gap(16.dp)
            both.Beside(
                { MailBodyView(pair.original, bleed = 10.dp, isHidden = !both.showsOriginal) }, { TranslatedBody(pair, isHidden = !both.showsTranslation) }, Modifier.graphicsLayer { alpha = shown.value },
            )
        }
        PageBar(
            { if (!plan.isPair) Segments(listOf(str(R.string.original_2), str(R.string.translation)), if (showsOriginal) 0 else 1, Modifier.width(220.dp)) { showsOriginal = it == 0 } },
            scrolled = { scroll.value.toFloat() },
            leading = { RoundButton(R.drawable.ic_close, str(R.string.close), onClick = ::close) },
        )
    }
}

/** Something of the original and the same of its translation, beginning at the same height. */
private class Both(private val plan: BilingualPlan, isOriginalChosen: Boolean) {
    val showsOriginal = plan.isPair || isOriginalChosen
    val showsTranslation = plan.isPair || !isOriginalChosen

    @Composable
    fun Beside(original: @Composable () -> Unit, translated: @Composable () -> Unit, modifier: Modifier = Modifier) = Layout(
        {
            Half(showsOriginal, original)
            Half(showsTranslation, translated)
        },
        modifier,
    ) { (left, right), constraints ->
        val first = left.measure(Constraints.fixedWidth(plan.original.width.roundToPx()))
        val second = right.measure(Constraints.fixedWidth(plan.translated.width.roundToPx()))
        // The one that is not in view stands well outside the window. It needs a place: without one, a web view
        // gives its page no width, and the paragraphs in view would be level with those of an endless column.
        val outside = 2 * constraints.maxWidth
        layout(constraints.maxWidth, maxOf(first.height, second.height)) {
            first.place(plan.original.x.roundToPx() - if (showsOriginal) 0 else outside, 0)
            second.place(plan.translated.x.roundToPx() + if (showsTranslation) 0 else outside, 0)
        }
    }

    @Composable
    private fun Half(isShown: Boolean, content: @Composable () -> Unit) =
        Box(if (isShown) Modifier else Modifier.outOfReach()) { content() }
}

// What stands above them

@Composable
private fun Label(text: String) = Box(Modifier.heightIn(min = 28.dp), Alignment.CenterStart) { Text(text, size = 13.5.sp, color = colors.ink3) }

@Composable
private fun TranslatedLabel(translation: MailTranslation, close: () -> Unit) {
    val target = Languages.name(translation.target).orEmpty()
    when (val state = translation.state) {
        MailTranslation.State.Original -> Label(str(R.string.translation_2, target))
        is MailTranslation.State.Translated -> Label(str(R.string.translation_3, target, state.service))
        MailTranslation.State.Working -> Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Label(str(R.string.translating))
            Spacer(Modifier.weight(1f))
            TextButton(str(R.string.stop), weight = Semibold) {
                close()
                stop(translation)
            }
        }
    }
}

/** Without a translation there is nothing to compare. It ends when the page is out of sight. */
private fun stop(translation: MailTranslation) {
    app.scope.launch {
        delay(450)
        translation.showOriginal()
    }
}

@Composable
private fun Title(text: String) = Selectable { Text(text, Modifier.semantics { heading() }, 22.sp, Bold, lineSpacing = 2f) }

@Composable
private fun TranslatedTitle(translation: MailTranslation, original: String) {
    val isWaiting = translation.state == MailTranslation.State.Working && translation.subject == null
    Box(Modifier.alpha(if (isWaiting) 0.25f else 1f)) { Title(translation.subject ?: original) }
}

// The translation

@Composable
private fun TranslatedBody(pair: BilingualPair, isHidden: Boolean) {
    val hasFailed = pair.translation.state == MailTranslation.State.Original
    Box {
        Box(if (hasFailed) Modifier.alpha(0f).clearAndSetSemantics {} else Modifier) { MailBodyView(pair.translated, bleed = 10.dp, isHidden = isHidden || hasFailed) }
        // Why it failed says the note that comes with it, as in the letter.
        if (hasFailed) {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(if (app.isOffline) str(R.string.connect_to_the_internet_to_translate) else str(R.string.this_message_couldnt_be_translated), size = 15.sp, color = colors.ink2)
                WideButton(str(R.string.retry), Modifier, ButtonKind.Soft, onClick = pair.translation::translate)
            }
        }
    }
}
