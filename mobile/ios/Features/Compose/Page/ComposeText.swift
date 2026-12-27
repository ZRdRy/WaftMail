import SwiftUI

/// The text of the message, and what stands below it: the signature, the files, the original.
struct ComposeText: View {
    var model: ComposeModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            editor
            if !model.signature.isEmpty {
                Text(verbatim: model.signature)
                    .font(15.5).lineSpacing(4.5).foregroundStyle(.ink3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 4)
                    .contentShape(.rect)
                    .onTapGesture { type() }
                    .accessibilityLabel(Text(plain: "签名：\(model.signature)"))
            }
            if !model.files.isEmpty { ComposeFiles(model: model).padding(.top, 14).id(Self.filesId) }
            ComposeOriginal(model: model)
            Color.clear.frame(height: 180).contentShape(.rect).onTapGesture { type() }.accessibilityHidden(true)
        }
        .padding(.horizontal, 20)
    }

    static let filesId = "files"

    private var editor: some View {
        EditorView(editor: model.editor)
            .overlay(alignment: .topLeading) {
                if model.editor.isEmpty, !model.drafting.isWriting {
                    Text("写点什么").font(17).foregroundStyle(.ink4).padding(.top, 3).allowsHitTesting(false).accessibilityHidden(true)
                }
            }
            .overlay(alignment: .topLeading) { if model.drafting.isWriting { WritingDot(editor: model.editor) } }
            .frame(minHeight: 71, alignment: .top)
            .padding(.top, 15)
            .padding(.bottom, 6)
            .contentShape(.rect)
            .onTapGesture { type() }
    }

    /// A tap below the text goes on at its end.
    private func type() {
        guard !model.editor.isLocked else { return }
        model.editor.focus(atEnd: true)
        model.keyboard.showKeyboard()
    }
}

/// Where the AI is writing.
struct WritingDot: View {
    var editor: Editor
    @State private var isDim = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Circle().fill(.brand).frame(width: 8, height: 8).opacity(isDim ? 0.35 : 1)
            .offset(x: editor.end.x + 4, y: editor.end.y - 4)
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(.easeInOut(duration: 0.4).repeatForever()) { isDim = true }
            }
            .accessibilityHidden(true)
    }
}

/// The files that go with the message.
private struct ComposeFiles: View {
    var model: ComposeModel

    var body: some View {
        VStack(spacing: 8) { ForEach(model.files) { row($0).transition(.opacity.combined(with: .scale(scale: 0.97))) } }
    }

    private func row(_ file: ComposeFile) -> some View {
        HStack(spacing: 12) {
            Image(systemName: fileIcon(filename: file.name, mimeType: file.mimeType))
                .font(.system(size: 20))
                .foregroundStyle(.white)
                .frame(width: 40, height: 48)
                .background(file.tint, in: .rect(cornerRadius: 10, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: file.name).font(15.5, .medium).foregroundStyle(.ink).lineLimit(1).truncationMode(.middle)
                if let size = file.size { Text(Int64(size), format: .byteCount(style: .file)).font(13).foregroundStyle(.ink3) }
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            if file.state == .reading { ProgressView().padding(.horizontal, 2) }
            Button { model.detach(file) } label: {
                Image(systemName: "xmark").font(.system(size: 15, weight: .medium)).foregroundStyle(.ink3).contentShape(.rect.inset(by: -15))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text(plain: "移除 \(file.name)"))
        }
        .padding(EdgeInsets(top: 11, leading: 11, bottom: 11, trailing: 16))
        .background(.wash, in: .rect(cornerRadius: 20, style: .continuous))
    }
}

/// The mail that is answered or forwarded. It stays as it is; folded, only a button shows it.
private struct ComposeOriginal: View {
    var model: ComposeModel
    @State private var isOpen = false
    @State private var isLate = false

    var body: some View {
        switch model.originalState {
        case .loading:
            HStack(spacing: 9) {
                ProgressView()
                Text("正在取原文…").font(14).foregroundStyle(.ink3)
            }
            .opacity(isLate ? 1 : 0)
            .padding(.top, 16)
            .task {
                try? await Task.sleep(for: .milliseconds(500))
                withAnimation(.easeOut(duration: 0.3)) { isLate = true }
            }
        case .failed(let reason):
            problem(reason).padding(.top, 16)
        case .settled:
            if let original = model.original { quote(original).padding(.top, 16) }
        }
    }

    private func problem(_ reason: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(plain: "原文没有取到：\(reason)").font(14).foregroundStyle(.ink)
            HStack(spacing: 18) {
                Button("重试", action: model.fetchOriginal)
                Button("不带原文") { withAnimation(Motion.standard) { model.leaveOriginalOut() } }
            }
            .font(14.5, .medium)
            .foregroundStyle(.brandText)
            .buttonStyle(.pressable)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.amberSoft, in: .rect(cornerRadius: 18, style: .continuous))
    }

    private func quote(_ original: KeptOriginal) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { withAnimation(Motion.standard) { isOpen.toggle() } } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 16, weight: .bold))
                    .foregroundStyle(isOpen ? .brandText : .ink2)
                    .frame(width: 44, height: 26)
                    .background(.wash2, in: .capsule)
                    .contentShape(.rect.inset(by: -9))
            }
            .buttonStyle(.pressable)
            .accessibilityLabel("引用")
            .accessibilityValue(isOpen ? Text("已展开") : Text("已收起"))
            if isOpen { opened(original).transition(.opacity) }
        }
    }

    private func opened(_ original: KeptOriginal) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 6) {
                if !original.title.isEmpty { Text(verbatim: original.title).font(13).foregroundStyle(.ink3) }
                QuotedMail(original: original, answered: model.answered)
            }
            .padding(.leading, 13)
            .overlay(alignment: .leading) { Capsule().fill(.hairline).frame(width: 2.5) }
            HStack(spacing: 18) {
                Button("移入正文") { model.moveOriginalIntoText() }
                Button("移除引用") { model.removeOriginal() }
            }
            .font(14.5, .medium)
            .foregroundStyle(.brandText)
            .buttonStyle(.pressable)
            .padding(.top, 10)
        }
        .padding(.top, 12)
    }
}

/// The original as it was written, a little smaller. A designed mail looks as it does in the reader.
private struct QuotedMail: View {
    var original: KeptOriginal
    var answered: MessageDetail?
    @State private var editor: Editor?
    @State private var isDesigned = false

    var body: some View {
        Group {
            if isDesigned {
                MailBodyView(message: answered ?? MessageDetail(quoted: original.content))
            } else if let editor {
                EditorView(editor: editor)
            } else {
                Color.clear.frame(height: 23)
            }
        }
        .task {
            guard editor == nil, !isDesigned else { return }
            let text = await Self.read(original.content)
            isDesigned = text.lines.contains { line in !line.style.kind.isText || line.spans.contains { $0.object != nil } }
            guard !isDesigned else { return }
            let shown = Editor(zoom: 15.0 / 17, isQuiet: true)
            shown.load(text)
            shown.isLocked = true
            editor = shown
        }
    }

    @concurrent nonisolated private static func read(_ html: String) async -> RichText { RichTextReader.read(html).trimmingEnd }
}

extension MessageDetail {
    /// HTML that is not a mail of its own, for the view that shows mail.
    fileprivate init(quoted html: String) {
        self.init(
            id: "quoted:\(html.hashValue)", threadId: "", accountId: "", rfcMessageId: "", subject: "", snippet: "", from: Participant(name: "", email: ""),
            to: [], cc: [], bcc: [], date: 0, isUnread: false, isStarred: false, isAnswered: false, isSent: false, isDraft: false, isSpam: false,
            htmlBody: html, textBody: "", trackerCount: 0, trackerVendors: [], attachments: [])
    }
}

extension ComposeFile {
    /// The colour of its tile, by kind.
    fileprivate var tint: Color {
        switch (name as NSString).pathExtension.lowercased() {
        case "pdf": Color(hex: 0xe5484d)
        case "xls", "xlsx", "csv", "numbers": Color(hex: 0x1f9d57)
        case "ppt", "pptx", "key": Color(hex: 0xe0762b)
        case "doc", "docx", "pages": Color(hex: 0x2f6fe0)
        default: Color(hex: mimeType.hasPrefix("image/") ? 0x2f9fe0 : 0x7d8797)
        }
    }
}
