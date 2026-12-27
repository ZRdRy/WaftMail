package app.waftmail.features.compose.ai

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import app.waftmail.R

/**
 * What the AI can do to a text that is there: first the text as a whole, then length, tone and language in
 * pairs. [action] is the name the mail code uses.
 */
enum class Polish(val action: String, @param:StringRes val title: Int, val sign: Sign) {
    Whole("polish", R.string.polish, Sign.Picture(R.drawable.ic_wand_stars)),
    Grammar("grammar", R.string.fix_wording_and_formatting, Sign.Picture(R.drawable.ic_spellcheck)),
    Organize("organize", R.string.organize_structure, Sign.Picture(R.drawable.ic_list_alt)),
    Shorter("shorter", R.string.more_concise, Sign.Picture(R.drawable.ic_compress)),
    Formal("formal", R.string.more_professional, Sign.Picture(R.drawable.ic_work)),
    English("translate_en", R.string.translate_to_english_2, Sign.Letters("En")),
    Longer("longer", R.string.more_detailed, Sign.Picture(R.drawable.ic_expand)),
    Friendly("friendly", R.string.friendlier, Sign.Picture(R.drawable.ic_mood)),
    Chinese("translate_zh", R.string.translate_to_chinese, Sign.Letters("中"));

    sealed interface Sign {
        data class Picture(@param:DrawableRes val icon: Int) : Sign
        data class Letters(val letters: String) : Sign
    }
}
