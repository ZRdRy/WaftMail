import Testing
import UIKit
@testable import Waft

/// The editor, used the way the keyboard and the buttons do.
@MainActor struct ComposeEditorTests {
    private let editor = Editor()
    private var view: ComposeTextView { editor.view }

    init() { editor.view.frame = CGRect(x: 0, y: 0, width: 360, height: 400) }

    private func type(_ text: String) { for letter in text { view.insertText(String(letter)) } }

    /// The keyboard asks before it deletes.
    private func backspace() {
        var range = view.selectedRange
        if range.length == 0, range.location > 0 { range = NSRange(location: range.location - 1, length: 1) }
        if editor.textView(view, shouldChangeTextIn: range, replacementText: "") { view.deleteBackward() }
    }

    private func select(_ start: Int, _ length: Int) { view.selectedRange = NSRange(location: start, length: length) }

    // MARK: Typing

    @Test func typingAndReturn() {
        #expect(editor.isEmpty && editor.isBlank)
        type("你好：\n\nBye")
        #expect(editor.text.html == "<div>你好：</div><div><br></div><div>Bye</div>")
        #expect(!editor.isEmpty && !editor.isBlank)
        for _ in 0..<5 { backspace() }
        #expect(editor.text.plainText == "你好：")
    }

    @Test func undoAndRedo() {
        type("abc")
        editor.toggle(.bullets)
        #expect(editor.text.html == "<ul><li>abc</li></ul>")
        view.undoManager?.undo()
        #expect(editor.text.html == "<div>abc</div>")
        view.undoManager?.undo()
        #expect(editor.isEmpty && view.undoManager?.canUndo == false)
        view.undoManager?.redo()
        view.undoManager?.redo()
        #expect(editor.text.html == "<ul><li>abc</li></ul>" && view.undoManager?.canRedo == false)
        type("d")
        #expect(editor.text.plainText == "• abcd")
        view.undoManager?.undo()
        #expect(editor.text.plainText == "• abc")
    }

    @Test func lettersThatAreStillBeingChosen() {
        type("a")
        editor.history.pause()
        view.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0))
        view.setMarkedText("ni hao", selectedRange: NSRange(location: 6, length: 0))
        view.insertText("你好")
        #expect(view.markedTextRange == nil)
        #expect(editor.text.html == "<div>a你好</div>")
        view.undoManager?.undo()
        #expect(editor.text.plainText == "a")
    }

    @Test func whileSomethingElseWritesNothingCanBeTyped() {
        type("a")
        editor.isLocked = true
        #expect(!editor.textView(view, shouldChangeTextIn: NSRange(location: 1, length: 0), replacementText: "b"))
        editor.isLocked = false
        type("b")
        #expect(editor.text.plainText == "ab")
    }

    // MARK: Looks

    @Test func boldWhileTyping() {
        type("a")
        editor.toggle(.bold)
        #expect(editor.formats.looks == .bold)
        type("b")
        editor.toggle(.bold)
        type("c")
        #expect(editor.text.html == "<div>a<strong>b</strong>c</div>")
        select(0, 3)
        #expect(editor.formats.looks.isEmpty)
        editor.toggle(.bold)
        #expect(editor.text.html == "<div><strong>abc</strong></div>")
        editor.toggle(.bold)
        #expect(editor.text.html == "<div>abc</div>")
    }

    @Test func aLinkEndsWhereItEnds() {
        type("see here")
        select(4, 4)
        editor.setLink("https://example.com")
        select(8, 0)
        type("!")
        #expect(editor.text.lines[0].spans.map(\.text) == ["see ", "here", "!"])
        #expect(editor.text.lines[0].spans[1].marks.link == "https://example.com" && editor.text.lines[0].spans[2].marks.isEmpty)
        select(6, 0)
        #expect(editor.selectedLink == "https://example.com")
        editor.setLink(nil)
        #expect(editor.text.html == "<div>see here!</div>")
    }

    // MARK: Lines

    @Test func aListGoesOnAndEnds() {
        editor.toggle(.numbers)
        #expect(!editor.isEmpty)
        type("一\n二\n\n后")
        #expect(editor.text.html == "<ol><li>一</li><li>二</li></ol><div>后</div>")
        #expect(editor.formats.line.list == nil)
    }

    @Test func backspaceTakesTheFormatFirst() {
        type("上\n题目")
        editor.toggle(.heading(1))
        select(2, 0)
        backspace()
        #expect(editor.text.html == "<div>上</div><div>题目</div>")
        backspace()
        #expect(editor.text.html == "<div>上题目</div>")
        // Each was one step.
        editor.history.undo()
        editor.history.undo()
        #expect(editor.text.html == "<div>上</div><h1>题目</h1>")
    }

    @Test func aRuleStandsByItselfAndGoesAsAWhole() {
        type("上")
        editor.insertRule()
        type("下")
        #expect(editor.text.html == "<div>上</div><hr><div>下</div>")
        select(4, 0)
        backspace()
        #expect(editor.text.html == "<div>上</div><div>下</div>")
    }

    @Test func codeKeepsItsLines() {
        type("a")
        editor.toggle(LineFormat.code)
        type("\n  b")
        #expect(editor.text.html == "<pre><code>a\n  b</code></pre>")
        type("\n\nc")
        #expect(editor.text.html == "<pre><code>a\n  b</code></pre><div>c</div>")
    }

    // MARK: Ready-made text

    @Test func pastedTextBringsItsFormat() throws {
        let board = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: board.name) }
        type("前后")
        select(1, 0)
        board.setItems([["public.html": Data("<p>一<script>x</script> <b>二</b></p>".utf8), "public.utf8-plain-text": "一 二"]])
        editor.paste(board)
        #expect(editor.text.html == "<div>前一 <b>二</b>后</div>")
        editor.paste(board, isPlain: true)
        #expect(editor.text.plainText == "前一 二一 二后")
        #expect(view.selectedRange == NSRange(location: 7, length: 0))
    }

    @Test func anAddressPastedOverWordsMakesALink() {
        let board = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: board.name) }
        type("here")
        select(0, 4)
        board.string = "https://example.com/a"
        editor.paste(board)
        #expect(editor.text.plainText == "here" && editor.text.lines[0].spans[0].marks.link == "https://example.com/a")
    }

    @Test func whatTheEditorCannotShowStaysWhileTyping() {
        let table = "<table><tbody><tr><td>一</td></tr></tbody></table>"
        editor.load(RichTextReader.read("<div>上</div>\(table)<div>下</div>"))
        select(1, 0)
        type("面\n")
        #expect(editor.text.html == "<div>上面</div><div><br></div>\(table)<div>下</div>")
    }

    @Test func undoBringsBackTheOriginal() {
        var original: KeptOriginal? = KeptOriginal(ReplyQuote(attribution: "", html: "<p>原文</p>", text: "原文"))
        editor.readOriginal = { original }
        editor.restoreOriginal = { original = $0 }
        type("a")
        editor.history.willChange(.command, at: 0)
        original = nil
        editor.history.undo()
        #expect(original != nil && editor.text.plainText == "a")
    }

    /// Whatever is typed and pressed, the text stays in order.
    @Test func anyMixtureOfChanges() {
        var chance = Chance(state: 11)
        let formats: [LineFormat] = [.heading(1), .heading(2), .body, .quote, .bullets, .numbers, .code]
        for _ in 0..<60 {
            editor.load(RichText())
            for _ in 0..<60 {
                let length = view.textStorage.length
                switch Int.random(in: 0..<12, using: &chance) {
                case 0...3: type("字a ")
                case 4, 5: view.insertText("\n")
                case 6: backspace()
                case 7: editor.toggle(formats.randomElement(using: &chance) ?? .body)
                case 8: editor.toggle([RichLooks.bold, .italic, .underline, .strike].randomElement(using: &chance) ?? .bold)
                case 9:
                    let start = Int.random(in: 0...length, using: &chance)
                    select(start, Int.random(in: 0...(length - start), using: &chance))
                case 10: Bool.random(using: &chance) ? editor.history.undo() : editor.history.redo()
                default:
                    let mixed = "<ul><li>x</li></ul><table><tr><td>y</td></tr></table>"
                    if Bool.random(using: &chance) { editor.insertRule() } else { editor.insert(RichTextReader.read(mixed)) }
                }
                let text = editor.text
                #expect(view.selectedRange.location <= view.textStorage.length)
                #expect(RichTextReader.read(text.html).plainText == text.plainText, "\(text.html)")
            }
        }
    }

    /// The same numbers in every run.
    private struct Chance: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state &+= 0x9e37_79b9_7f4a_7c15
            var mixed = state
            mixed = (mixed ^ (mixed >> 30)) &* 0xbf58_476d_1ce4_e5b9
            mixed = (mixed ^ (mixed >> 27)) &* 0x94d0_49bb_1331_11eb
            return mixed ^ (mixed >> 31)
        }
    }
}
