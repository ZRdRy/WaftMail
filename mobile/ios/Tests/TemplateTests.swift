import Foundation
import Testing
@testable import Waft

/// Reply templates in the desktop app's format.
struct TemplateTests {
    @Test func paragraphsAndSignsSurviveTheRoundTrip() {
        let template = Prefs.Template(id: "1", name: "收到", text: "你好，\n\n价格 < 100 & \"好\"\n谢谢")
        let read = Prefs.Template.list(json: Prefs.Template.json([template]))
        #expect(read.map(\.text) == [template.text])
        #expect(read.map(\.id) == ["1"] && read.map(\.name) == ["收到"])
    }

    @Test func desktopTemplatesAreReadAsPlainText() {
        let json = #"[{"id":"7","name":"周报","html":"<p>本周：</p><ul><li>一</li><li>二</li></ul><p><b>下周</b>&nbsp;见<br>再会</p>"}]"#
        let template = Prefs.Template.list(json: json).first
        #expect(template?.text == "本周：\n• 一\n• 二\n下周 见\n再会")
        #expect(template?.id == "7" && template?.name == "周报")
    }

    @Test func formattingStaysUntilTheTextIsChanged() throws {
        let json = #"[{"id":"7","name":"周报","html":"<p><b>下周</b>见</p>"}]"#
        var template = try #require(Prefs.Template.list(json: json).first)
        template.name = "周报（新）"
        template.text = "下周见"
        #expect(Prefs.Template.json([template]).contains("<b>下周"))
        template.text = "下周再见"
        #expect(!Prefs.Template.json([template]).contains("<b>"))
    }

    @Test @MainActor func templatesOfAnotherDeviceAreNotSavedBack() {
        let prefs = Prefs(store: UserDefaults(suiteName: "app.waftmail.tests.templates")!)
        var saved = 0
        prefs.saveTemplates = { _ in saved += 1 }
        prefs.show([Prefs.Template(id: "1", name: "收到", text: "收到，谢谢")])
        #expect(prefs.templates.map(\.name) == ["收到"] && saved == 0)
        prefs.templates[0].name = "好的"
        #expect(saved == 1)
    }

    @Test func somethingElseIsNoTemplate() {
        #expect(Prefs.Template.list(json: "not a list") == [])
    }
}
