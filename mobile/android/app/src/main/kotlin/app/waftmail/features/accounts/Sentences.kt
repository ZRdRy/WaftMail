package app.waftmail.features.accounts

import app.waftmail.ui.Words

/** What stands between two sentences: a space, except in Chinese and Japanese. */
fun sentenceGap(language: String = Words.resources.configuration.locales[0].language): String = if (language == "zh" || language == "ja") "" else " "

/** These sentences as one text. */
fun List<String>.asOneText(gap: String = sentenceGap()): String = joinToString(gap, transform = String::trim)
