import ImageIO
import UniformTypeIdentifiers
import WebKit

/// Hands the pictures of a mail to its page: those attached to it, and those on the network once
/// the reader lets them load. The page itself has no way to the network.
final class MailPictures: NSObject, WKURLSchemeHandler {
    weak var mail: MailBody?
    private var tasks: [ObjectIdentifier: Task<Void, Never>] = [:]

    func webView(_ webView: WKWebView, start request: any WKURLSchemeTask) {
        let id = ObjectIdentifier(request)
        tasks[id] = Task {
            let picture = await picture(at: request.request.url)
            // A request that was stopped must not be answered.
            guard !Task.isCancelled, let url = request.request.url else { return }
            tasks[id] = nil
            guard let picture else { return request.didFailWithError(URLError(.resourceUnavailable)) }
            request.didReceive(picture.answer(to: url))
            request.didReceive(picture.data)
            request.didFinish()
        }
    }

    func webView(_ webView: WKWebView, stop request: any WKURLSchemeTask) {
        tasks.removeValue(forKey: ObjectIdentifier(request))?.cancel()
    }

    private func picture(at url: URL?) async -> Picture? {
        guard let mail, let url, let name = url.query(percentEncoded: false) else { return nil }
        if url.host() == "attached" {
            guard let data = await mail.attachedPicture(name) else { return nil }
            return await Picture.read(data)
        }
        guard let address = URL(string: name), await mail.mayLoad(name) else { return nil }
        return await RemotePictures.shared.picture(at: address)
    }
}

/// A picture that was looked at before the page gets it.
nonisolated struct Picture: Sendable {
    var data: Data
    var type: String

    /// Allows our script in the page to look at the colours, as it does in the dark.
    func answer(to url: URL) -> URLResponse {
        let headers = ["Content-Type": type, "Content-Length": "\(data.count)", "Access-Control-Allow-Origin": "*"]
        return HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: headers)
            ?? URLResponse(url: url, mimeType: type, expectedContentLength: data.count, textEncodingName: nil)
    }

    /// Whatever a server calls it, only something the system knows as a picture goes to the page.
    /// One of many megapixels is made smaller first.
    @concurrent static func read(_ data: Data) async -> Picture? {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let name = CGImageSourceGetType(source) as String?, let type = UTType(name)?.preferredMIMEType,
              let size = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = size[kCGImagePropertyPixelWidth] as? Int, let height = size[kCGImagePropertyPixelHeight] as? Int,
              width > 0, height > 0 else { return nil }
        if width.multipliedReportingOverflow(by: height).partialValue <= 16_000_000 { return Picture(data: data, type: type) }
        let options = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: 2400,
        ] as CFDictionary
        guard let smaller = CGImageSourceCreateThumbnailAtIndex(source, 0, options) else { return nil }
        let written = NSMutableData()
        guard let target = CGImageDestinationCreateWithData(written, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(target, smaller, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        return CGImageDestinationFinalize(target) ? Picture(data: written as Data, type: "image/jpeg") : nil
    }
}

/// Fetches pictures from the network without saying more than has to be said: no cookies, no
/// referrer, the same name for every reader, and nothing kept on the phone.
nonisolated final class RemotePictures: NSObject, Sendable {
    static let shared = RemotePictures()

    private static let largest = 16 << 20

    private let session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.timeoutIntervalForRequest = 30
        configuration.timeoutIntervalForResource = 30
        configuration.httpAdditionalHeaders = [
            "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148",
            "Accept": "image/avif,image/webp,image/png,image/jpeg,image/gif;q=0.9,*/*;q=0.1",
            "Accept-Language": "*",
        ]
        return URLSession(configuration: configuration)
    }()
    /// A cache may be used from any thread.
    private nonisolated(unsafe) let kept: NSCache<NSURL, Kept> = {
        let cache = NSCache<NSURL, Kept>()
        cache.totalCostLimit = 32 << 20
        return cache
    }()

    private final class Kept: Sendable {
        let picture: Picture
        init(_ picture: Picture) { self.picture = picture }
    }

    @concurrent func picture(at address: URL) async -> Picture? {
        #if DEBUG
        if Launch.isDemo { return await sample(address) }
        #endif
        guard let url = Self.allowed(address) else { return nil }
        if let known = kept.object(forKey: url as NSURL) { return known.picture }
        guard let (bytes, answer) = try? await session.bytes(for: URLRequest(url: url), delegate: Redirects()),
              (answer as? HTTPURLResponse)?.statusCode == 200, answer.expectedContentLength <= Self.largest else { return nil }
        var data = Data()
        data.reserveCapacity(max(64 << 10, Int(answer.expectedContentLength)))
        do {
            for try await byte in bytes {
                data.append(byte)
                if data.count > Self.largest { return nil }
            }
        } catch { return nil }
        guard let picture = await Picture.read(data) else { return nil }
        kept.setObject(Kept(picture), forKey: url as NSURL, cost: picture.data.count)
        return picture
    }

    /// Only encrypted, only without a name and password, and never an address that is not real or
    /// that leads to a device near the reader: a number instead of a name, or a name of the home.
    static func allowed(_ address: URL) -> URL? {
        guard var parts = URLComponents(url: address, resolvingAgainstBaseURL: false), parts.user == nil, parts.password == nil,
              let host = parts.host?.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: ".")),
              let end = host.split(separator: ".").last, host.contains("."), end.contains(where: \.isLetter), !host.contains(":") else { return nil }
        if parts.scheme?.lowercased() == "http", parts.port == nil { parts.scheme = "https" }
        guard parts.scheme?.lowercased() == "https" else { return nil }
        guard !["test", "example", "invalid", "localhost", "local", "internal", "lan", "home", "arpa"].contains(String(end)) else { return nil }
        return parts.url
    }

    /// Follows a few redirects, each under the same rules.
    private final class Redirects: NSObject, URLSessionTaskDelegate {
        @MainActor private var count = 0

        func urlSession(
            _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
            completionHandler follow: @escaping @Sendable (URLRequest?) -> Void
        ) {
            let url = request.url.flatMap(RemotePictures.allowed)
            Task { @MainActor in
                count += 1
                follow(count <= 5 ? url.map { URLRequest(url: $0) } : nil)
            }
        }
    }

    #if DEBUG
    /// The fictional mailbox has its pictures in the app.
    private func sample(_ address: URL) async -> Picture? {
        guard let data = try? await CoreBridge.shared.call("demo_picture", JSONEncoder().encode(["url": address.absoluteString])),
              let url = try? JSONDecoder().decode(String?.self, from: data), let picture = MailContent.data(of: url) else { return nil }
        return await Picture.read(picture)
    }
    #endif
}
