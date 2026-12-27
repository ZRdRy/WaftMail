import UIKit
import UniformTypeIdentifiers

/// What is dragged in from another page or another app: words, which go into a text, or a file.
/// Reading it has to begin in the moment it is dropped (`Task.immediate`); later it is refused.
nonisolated extension NSItemProvider {
    var isWords: Bool {
        let types = registeredContentTypes
        // A picture from a website also has the address it is at.
        if types.contains(where: { $0.conforms(to: .image) || $0.conforms(to: .audiovisualContent) || $0.conforms(to: .pdf) }) { return false }
        if types.contains(where: { $0.conforms(to: .url) && !$0.conforms(to: .fileURL) }) { return true }
        // A text file has a name, and can be opened where it is.
        guard suggestedName == nil, registeredContentTypesForOpenInPlace.isEmpty else { return false }
        return types.contains { $0.conforms(to: .plainText) || $0.conforms(to: .html) || $0.conforms(to: .rtf) }
    }

    /// What to read it as if it is a file. Photos come as they are and as JPEG, which everybody can open.
    var fileType: UTType? {
        guard !isWords else { return nil }
        let types = registeredContentTypes.filter { $0.conforms(to: .data) && !$0.conforms(to: .url) }
        guard let first = types.first else { return nil }
        return first.conforms(to: .heic) || first.conforms(to: .heif) ? types.first { $0 == .jpeg } ?? first : first
    }

    /// Its own name, with the ending its type has.
    func fileName(as type: UTType) -> String {
        let given = (suggestedName ?? "").components(separatedBy: CharacterSet(charactersIn: "/\\:").union(.controlCharacters)).joined(separator: "_")
            .trimmingCharacters(in: .whitespaces)
        let isPicture = type.conforms(to: .image)
        let name = given.isEmpty || given.hasPrefix(".") ? String(localized: isPicture ? "图片" : Words.oneAttachment) : given
        let ending = (name as NSString).pathExtension
        if !ending.isEmpty, UTType(filenameExtension: ending)?.conforms(to: type) == true { return name }
        return (type.preferredFilenameExtension ?? (isPicture ? "png" : nil)).map { "\(name).\($0)" } ?? name
    }

    /// Words, and HTML of them if there is.
    func words() -> Task<(plain: String, html: String?), Never> {
        let html = Task.immediate { () -> String? in
            guard hasItemConformingToTypeIdentifier(UTType.html.identifier) else { return nil }
            let data = await withCheckedContinuation { answer in
                _ = loadDataRepresentation(for: .html) { data, _ in answer.resume(returning: data) }
            }
            return data.flatMap { String(data: $0, encoding: .utf8) ?? String(data: $0, encoding: .utf16) }
        }
        let plain = Task.immediate { () -> String? in
            guard canLoadObject(ofClass: String.self) else { return nil }
            return await withCheckedContinuation { answer in _ = loadObject(ofClass: String.self) { text, _ in answer.resume(returning: text) } }
        }
        let link = Task.immediate { () -> String? in
            guard canLoadObject(ofClass: URL.self) else { return nil }
            return await withCheckedContinuation { answer in _ = loadObject(ofClass: URL.self) { url, _ in answer.resume(returning: url?.absoluteString) } }
        }
        return Task {
            let words = await plain.value, address = await link.value
            return (words ?? address ?? "", await html.value)
        }
    }
}
