import Observation
import SwiftUI

/// The body of one message on screen: its text from the mail code, the page it is drawn on, and
/// what the reader has done with it.
@Observable
final class MailBody {
    enum Phase: Equatable {
        case loading
        case ready
        case failed(String)
    }

    private(set) var message: MessageDetail
    private(set) var phase = Phase.loading
    private(set) var content = MailContent()

    /// Pictures from the network are in view: the settings allow them, or the reader asked.
    private(set) var showsPictures = false
    private(set) var wasAsked = false
    /// The pictures of this sender are always shown.
    private(set) var isTrusted = false
    /// The reader wants a designed mail on its own white sheet, or not, whatever the settings say.
    var isDarkened: Bool?

    /// What the page says about itself once it is drawn.
    private(set) var isDrawn = false
    private(set) var isSheet = false
    private(set) var height: CGFloat
    /// Counts the pages drawn: a new one has no translation and no marks of a search yet.
    private(set) var pages = 0
    /// Counts the times translations were put in place, or taken out: they move what is below them.
    private(set) var changes = 0
    /// Counts the times a page that was drawn anew came back to the reader's place.
    private(set) var returns = 0

    /// Where the reader is, unless that is at the very top.
    @ObservationIgnored var place: MailPlace?
    /// The parts of quoted history the reader opened, by their numbers.
    @ObservationIgnored var openQuotes: [Int] = []
    /// One of two pages beside each other, the mail as it was written and its translation.
    @ObservationIgnored private(set) var isBeside = false
    /// The paragraphs in another language, as text with numbered marks.
    @ObservationIgnored private var foreign: [String] = []

    @ObservationIgnored private var stages: [Stage] = []
    @ObservationIgnored private var inlinePictures: Task<[String: String], Never>?
    @ObservationIgnored private var core = CoreClient()
    @ObservationIgnored private var blocksTrackers = true

    /// What the mail is drawn in. While a display is folded or turned there are two for a moment:
    /// the newer one counts, the other is about to go.
    var web: MailWebView? { stages.last { $0.web != nil }?.web }

    var hasFailed: Bool { if case .failed = phase { true } else { false } }

    init(_ message: MessageDetail) {
        self.message = message
        height = Self.heights[Self.key(message)] ?? 0
    }

    /// Another page of the same mail, which shows as much of it, to stand beside one like it.
    func pageBeside() -> MailBody {
        let page = MailBody(message)
        (page.phase, page.content, page.core) = (phase, content, core)
        (page.showsPictures, page.isDarkened, page.openQuotes, page.isBeside) = (showsPictures, isDarkened, openQuotes, true)
        page.blocksTrackers = blocksTrackers
        page.height = 0
        return page
    }

    // MARK: Loading

    func load(_ app: AppModel) async {
        guard phase != .ready else { return }
        core = app.core
        blocksTrackers = app.settings.blockTrackers
        if phase != .loading { phase = .loading }
        do {
            let key = Self.key(message) + (blocksTrackers ? "" : "+trackers")
            if let known = Self.known.object(forKey: key as NSString) {
                content = known.content
            } else {
                content = try await prepared(blockTrackers: blocksTrackers)
                Self.known.setObject(Known(content), forKey: key as NSString, cost: content.html.utf8.count)
            }
            if content.remotePictures > 0 { showsPictures = await mayShowPictures(app) }
            try Task.checkCancellation()
            phase = .ready
        } catch is CancellationError {
        } catch {
            phase = .failed(error.localizedDescription)
        }
    }

    private func prepared(blockTrackers: Bool) async throws -> MailContent {
        let body = try await loadedBody()
        guard !PlainMail.isPlain(body.htmlBody) else { return MailContent(plain: body.textBody) }
        let mail = try await core.prepareHTML(body.htmlBody, showRemoteImages: true, blockTrackers: blockTrackers)
        return MailContent(mail, text: body.textBody, previews: body.inlinePreviews)
    }

    private func loadedBody() async throws -> MessageBody {
        if !message.htmlBody.isEmpty || !message.textBody.isEmpty {
            return MessageBody(htmlBody: message.htmlBody, textBody: message.textBody, inlinePreviews: [:])
        }
        if let version = message.bodyVersion, let body = try await core.body(of: message.id, version: version) { return body }
        // The body was replaced since the conversation was read, as when a draft was edited elsewhere.
        let messages = try await core.thread(message.threadId, spam: message.isSpam)?.messages ?? []
        if let current = messages.first(where: { $0.id == message.id }), let version = current.bodyVersion {
            message = current
            if let body = try await core.body(of: message.id, version: version) { return body }
        }
        throw CoreError(message: String(localized: "邮件内容已更新，请刷新后重试"))
    }

    // MARK: Pictures

    /// Pictures from the network tell their sender that the mail was read. They load by
    /// themselves only when the settings say so and nothing is wrong with the mail, or when the
    /// reader trusts this sender.
    private func mayShowPictures(_ app: AppModel) async -> Bool {
        guard !message.isSpam else { return false }
        var isWanted = !app.settings.blockRemoteImages
        if !isWanted, let senders = try? await core.allowedImageSenders() {
            isTrusted = senders.contains { $0.caseInsensitiveCompare(message.from.email) == .orderedSame }
            isWanted = isTrusted
        }
        guard isWanted else { return false }
        var verdict = message.securityAnalysis
        if verdict == nil { verdict = try? await core.analyzeSecurity(message.id) }
        return ["safe", "caution"].contains(verdict?.riskLevel)
    }

    /// Whether a picture from the network may come. The trackers among those in the mail are gone already, but
    /// its styles may ask for others.
    func mayLoad(_ address: String) async -> Bool {
        guard showsPictures else { return false }
        guard blocksTrackers else { return true }
        return (try? await core.isTracker(address)) != true
    }

    func showPictures() {
        guard !showsPictures else { return }
        wasAsked = true
        showsPictures = true
    }

    /// The reader decided to see this sender's pictures from now on.
    func trust() {
        isTrusted = true
        wasAsked = false
    }

    /// Whether an attached picture stands in the text, rather than below it.
    func embeds(_ attachment: AttachmentInfo) -> Bool {
        guard let id = attachment.contentId else { return false }
        return content.pictures.contains(MailContent.pictureName(id))
    }

    /// A picture attached to the mail, by the name its text calls it.
    func attachedPicture(_ name: String) async -> Data? {
        let name = MailContent.pictureName(name)
        guard let attachment = message.attachments.first(where: { $0.contentId.map(MailContent.pictureName) == name }) else { return nil }
        if let preview = content.previews[attachment.id] ?? attachment.previewDataUrl { return MailContent.data(of: preview) }
        if inlinePictures == nil { inlinePictures = Task { await loadInlinePictures() } }
        return await inlinePictures?.value[attachment.id].flatMap(MailContent.data)
    }

    private func loadInlinePictures() async -> [String: String] {
        guard let version = message.bodyVersion else { return [:] }
        let missing = message.attachments.filter { embeds($0) && content.previews[$0.id] == nil && $0.previewDataUrl == nil }.map(\.id)
        var found: [String: String] = [:]
        for start in stride(from: 0, to: missing.count, by: 8) {
            let ids = Array(missing[start..<min(start + 8, missing.count)])
            guard let loaded = try? await core.inlineImages(of: message.id, version: version, attachmentIds: ids) else { continue }
            for attachment in loaded { found[attachment.id] = attachment.previewDataUrl }
        }
        return found
    }

    // MARK: The page

    private struct Stage { weak var web: MailWebView? }

    func isShown(in web: MailWebView) {
        guard !stages.contains(where: { $0.web === web }) else { return }
        stages = stages.filter { $0.web != nil } + [Stage(web: web)]
    }

    func isGone(from web: MailWebView) {
        let counted = self.web === web
        stages.removeAll { $0.web == nil || $0.web === web }
        // An older one that stays after all has missed what was done since, such as a translation.
        if counted { self.web?.drawAnew() }
    }

    func pageIsReady(height: CGFloat, isSheet: Bool) {
        self.isSheet = isSheet
        pages += 1
        resize(height)
        isDrawn = true
    }

    func resize(_ height: CGFloat) {
        guard self.height != height else { return }
        self.height = height
        if !isBeside { Self.heights[Self.key(message)] = height }
    }

    func isBackInPlace() { returns += 1 }

    /// The paragraphs that are not in the target language, as text with numbered marks.
    func paragraphs(for target: String) async -> [String] {
        // The page may still be on its way when the reader already wants it translated.
        for _ in 0..<200 where web?.isReady != true { try? await Task.sleep(for: .milliseconds(30)) }
        foreign = await web?.run("return waft.paragraphs(target)", ["target": target]) as? [String] ?? []
        changes += 1
        return foreign
    }

    /// Puts translations in place, by the paragraphs they are for: those without one stay as they
    /// were, and the others go on waiting for theirs.
    func place(_ translations: [String: String?]) async {
        let texts = foreign.map { paragraph -> Any in translations[paragraph].map { $0 ?? "" } ?? NSNull() }
        _ = await web?.run("waft.translated(texts)", ["texts": texts])
        changes += 1
    }

    func showOriginal() async {
        _ = await web?.run("waft.original()")
        changes += 1
    }

    /// How far down its paragraphs stand by themselves.
    func tops() async -> [Double] { await web?.run("return waft.tops()") as? [Double] ?? [] }

    /// Moves them down to where those of the page beside this one are, as far as they are behind.
    /// Returns the same as `tops`.
    @discardableResult func level(with tops: [Double]) async -> [Double] {
        await web?.run("return waft.level(tops)", ["tops": tops]) as? [Double] ?? []
    }

    /// Marks every place with these words, and returns how many there are.
    func find(_ words: String) async -> Int {
        await web?.run("return waft.find(words)", ["words": words]) as? Int ?? 0
    }

    /// Marks one of them as the current one and scrolls it into view; without a number, none.
    func goTo(_ number: Int?) async {
        let place = await web?.run("return waft.goTo(number)", ["number": number ?? -1]) as? [String: Double]
        guard number != nil, let place, let top = place["top"], let height = place["height"] else { return }
        web?.reveal(top: top, height: height)
    }

    // MARK: What was loaded before

    private final class Known {
        let content: MailContent
        init(_ content: MailContent) { self.content = content }
    }

    /// Bodies stay at hand for a while, so that going back to a mail shows it at once.
    private static let known: NSCache<NSString, Known> = {
        let cache = NSCache<NSString, Known>()
        cache.totalCostLimit = 8 << 20
        return cache
    }()
    /// How tall each was drawn, so that what stands below does not jump the next time.
    private static var heights: [String: CGFloat] = [:]

    private static func key(_ message: MessageDetail) -> String { "\(message.id)/\(message.bodyVersion ?? 0)" }
}

/// What the page of a message is made of.
nonisolated struct MailContent: Sendable {
    /// Safe HTML, from the mail code or made of plain text.
    var html = ""
    /// The colours of the page it was written on.
    var pageStyle = ""
    /// That page is of the kind that is laid out by the standard.
    var isStandard = false
    var text = ""
    var remotePictures = 0
    var trackers = 0
    /// Quoted mail is all there is to it, so it is not folded away.
    var isAllQuote = false
    /// The attached pictures the text shows, by their content ids.
    var pictures: Set<String> = []
    /// Those that were small enough to come along, as data URLs by attachment id.
    var previews: [String: String] = [:]

    init() {}

    init(plain text: String) {
        self.text = text
        html = PlainMail.html(text)
        isAllQuote = html.hasPrefix("<div class=\"text\"></div>")
    }

    init(_ mail: PreparedMail, text: String, previews: [String: String]) {
        html = mail.html
        pageStyle = mail.pageStyle
        isStandard = mail.isStandard
        self.text = text
        remotePictures = mail.remoteImages
        trackers = mail.trackers
        pictures = Set(html.matches(of: #/(?i)["'(]\s*cid:([^"')\s>]+)/#).map { Self.pictureName(String($0.1)) })
        self.previews = previews
    }

    /// Content ids are written with and without brackets, in any case, and escaped in addresses.
    static func pictureName(_ id: String) -> String {
        let name = id.trimmingCharacters(in: .whitespaces.union(CharacterSet(charactersIn: "<>")))
        return (name.removingPercentEncoding ?? name).lowercased()
    }

    /// The bytes of a `data:` URL that holds a picture made of pixels.
    static func data(of url: String) -> Data? {
        guard url.hasPrefix("data:image/"), !url.hasPrefix("data:image/svg"), let comma = url.firstIndex(of: ",") else { return nil }
        return Data(base64Encoded: String(url[url.index(after: comma)...]))
    }
}
