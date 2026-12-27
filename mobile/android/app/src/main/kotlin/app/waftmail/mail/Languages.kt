package app.waftmail.mail

import android.icu.text.LocaleDisplayNames
import android.icu.util.ULocale
import android.view.textclassifier.TextClassificationManager
import android.view.textclassifier.TextLanguage
import app.waftmail.core.CoreText
import app.waftmail.core.TranslationConfig
import app.waftmail.stores.app
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Which language a text is in, and which one the reader reads. */
object Languages {
    /** The language of a text as a code like `en` or `zh`, if it is clear enough. */
    suspend fun of(text: String): String? = withContext(Dispatchers.Default) {
        val part = text.take(4000)
        guess(part) ?: runCatching {
            // Knows many more, on most phones.
            val answer = app.context.getSystemService(TextClassificationManager::class.java).textClassifier.detectLanguage(TextLanguage.Request.Builder(part).build())
            if (answer.localeHypothesisCount == 0) return@runCatching null
            val best = answer.getLocale(0)
            best.language.takeIf { answer.getConfidenceScore(best) > 0.5f && it.isNotEmpty() && it != "und" }
        }.getOrNull()
    }

    /**
     * What the letters say, and in a text of Latin letters the short words that every sentence needs.
     * Says nothing when two are close to each other.
     */
    fun guess(text: String): String? {
        val counts = HashMap<Character.UnicodeScript, Int>()
        var letters = 0
        text.codePoints().forEach { point ->
            if (!Character.isLetter(point)) return@forEach
            letters += 1
            counts.merge(Character.UnicodeScript.of(point), 1, Int::plus)
        }
        if (letters < 2) return null
        fun share(vararg scripts: Character.UnicodeScript) = scripts.sumOf { counts[it] ?: 0 }.toFloat() / letters
        val han = share(Character.UnicodeScript.HAN)
        val kana = share(Character.UnicodeScript.HIRAGANA, Character.UnicodeScript.KATAKANA)
        return when {
            // A Chinese letter has names and terms in Latin letters, and each of its own stands for a word.
            kana > 0.05f && han + kana > 0.25f -> "ja"
            share(Character.UnicodeScript.HANGUL) > 0.25f -> "ko"
            han > 0.25f -> "zh"
            share(Character.UnicodeScript.CYRILLIC) > 0.5f -> if (text.any { it in "іїєґІЇЄҐ" }) "uk" else if (text.any { it in "ыэёъЫЭЁЪ" }) "ru" else null
            share(Character.UnicodeScript.GREEK) > 0.5f -> "el"
            share(Character.UnicodeScript.HEBREW) > 0.5f -> "he"
            share(Character.UnicodeScript.THAI) > 0.5f -> "th"
            share(Character.UnicodeScript.LATIN) > 0.5f -> latin(text)
            else -> null
        }
    }

    private fun latin(text: String): String? {
        val words = WORD.findAll(text.lowercase()).map { it.value }.take(600).toList()
        val hits = SMALL.mapValues { (_, small) -> words.count(small::contains) }.entries.sortedByDescending { it.value }
        val (best, second) = hits
        return best.key.takeIf { best.value >= 2 && best.value >= words.size * 0.08 && best.value > second.value * 1.4 }
    }

    private val WORD = Regex("""\p{L}+""")
    private val SMALL = mapOf(
        "en" to "the and of to is in you for that with your this are have on be we it not from will our",
        "fr" to "le la les des et est vous une dans pour que qui votre nous pas sur avec au ce du je",
        "es" to "el la los las y que en por para con una su es del se lo tu más no como al",
        "de" to "der die das und ist sie nicht mit für ein eine auf den von zu im ihre wir es dem ich",
        "it" to "il lo la gli che di per non è una con sono del della in tuo questo e si le ti",
        "pt" to "o a os as que de não uma para com por em do da seu você no na é um e",
        "nl" to "de het een en van is dat je niet op te voor met zijn u uw wij deze naar aan",
        "pl" to "i w nie na się z do jest że to jak o od dla za przez po są twoje czy",
        "id" to "yang dan di untuk dengan ini anda dari tidak akan pada itu kami adalah atau ke kita",
        "ca" to "el la els les i que de amb per una és del no més aquest en als pel us",
        "sv" to "och att det är en som på för av med inte ett den till du har vi om din",
        "tr" to "ve bir bu için ile olarak çok daha de da en sizin olan ya gibi değil",
        "vi" to "và của là có cho không được với các một trong người bạn này đã những",
    ).mapValues { it.value.split(' ').toSet() }

    /** "英文", "简体中文", in the language of the interface. */
    fun name(code: String?): String? {
        if (code.isNullOrEmpty()) return null
        // The mail code names Chinese by its places.
        val wanted = if (!code.startsWith("zh-")) code else if (code in listOf("zh-TW", "zh-HK", "zh-MO", "zh-Hant")) "zh-Hant" else "zh-Hans"
        val language = CoreText.language(app.context)
        val name = LocaleDisplayNames.getInstance(ULocale.forLanguageTag(language), LocaleDisplayNames.DialectHandling.DIALECT_NAMES).localeDisplayName(ULocale.forLanguageTag(wanted))
        // What is written, not spoken.
        return if (language.startsWith("zh") && (name.endsWith('语') || name.endsWith('語'))) name.dropLast(1) + "文" else name
    }

    fun isSame(one: String, other: String) = Locale.forLanguageTag(one).language == Locale.forLanguageTag(other).language

    /** The language mail is translated into: the one chosen in the settings, else the interface's. */
    fun target(config: TranslationConfig): String =
        if (config.targetLanguage.isEmpty() || config.targetLanguage == "auto") CoreText.language(app.context) else config.targetLanguage
}
