import Testing
@testable import Waft

/// Messages of the mail code in another language, by the desktop app's rules.
struct CoreTextTests {
    let english = CoreText(texts: [
        "连接成功（模型：{0}）": "Connected (model: {0})",
        "AI 服务暂时出错（{0}），请稍后重试": "The AI service is having trouble ({0}). Try again later.",
        "收信失败": "Couldn’t get mail",
        "网络连接已断开": "The network connection was lost",
        "{0} 目前只收信": "{0} only receives mail",
    ])

    @Test func textsAreTranslatedWhole() {
        #expect(english.translate("收信失败") == "Couldn’t get mail")
    }

    @Test func valuesKeepTheirPlace() {
        #expect(english.translate("连接成功（模型：deepseek-flash）") == "Connected (model: deepseek-flash)")
        #expect(english.translate("AI 服务暂时出错（503），请稍后重试") == "The AI service is having trouble (503). Try again later.")
    }

    @Test func aHeadingIsTranslatedBeforeItsDetail() {
        #expect(english.translate("收信失败：connection reset") == "Couldn’t get mail · connection reset")
        #expect(english.translate("收信失败：网络连接已断开") == "Couldn’t get mail · The network connection was lost")
        #expect(english.translate("imap.example.com: 网络连接已断开") == "imap.example.com: The network connection was lost")
    }

    @Test func whatIsUnknownStaysAsItCame() {
        #expect(english.translate("完全未知的错误") == "完全未知的错误")
        #expect(english.translate("connection reset") == "connection reset")
        #expect(CoreText(texts: [:]).translate("收信失败") == "收信失败")
    }
}
