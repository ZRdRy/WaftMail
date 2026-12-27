package app.waftmail.stores

import app.waftmail.R
import app.waftmail.core.AiReplyPreset
import app.waftmail.core.AiReplySettings
import app.waftmail.ui.text

/** The quick replies and tones of the AI, as the user set them; until then what every new install starts with, in the language of the interface. */
val AppModel.aiReply: AiReplySettings
    get() = settings.aiReply ?: AiReplySettings(
        quickReplies = listOf(
            AiReplyPreset("confirm", text(R.string.confirm_politely), text(R.string.politely_confirm_receipt_agree_and_help)),
            AiReplyPreset("followup", text(R.string.ask_for_details), text(R.string.politely_ask_for_key_details_dates)),
            AiReplyPreset("thanks", text(R.string.thank_sincerely), text(R.string.thank_them_sincerely_and_close_briefly)),
            AiReplyPreset("decline", text(R.string.decline_politely), text(R.string.gently_decline_or_postpone)),
        ),
        tones = listOf(
            AiReplyPreset("professional", text(R.string.professional), text(R.string.professional_measured_and_polite)),
            AiReplyPreset("concise", text(R.string.concise), text(R.string.brief_and_straight_to_the_point)),
            AiReplyPreset("friendly", text(R.string.warm_and_natural), text(R.string.warm_and_natural_personal_but_still)),
        ),
        defaultTone = "professional", guidance = "",
    )
