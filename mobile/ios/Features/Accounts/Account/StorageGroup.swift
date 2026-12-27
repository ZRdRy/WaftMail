import SwiftUI

/// What the mailbox keeps on this phone although its server has it too, and giving that space back.
struct StorageGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app
    @State private var info: LocalStorageInfo?
    @State private var running: Part?

    private enum Part { case attachments, bodies }

    var body: some View {
        // A stack is there even with nothing in it; an empty group would never ask for the sizes.
        VStack(spacing: 0) {
            if let info, info.canClear {
                CellGroup(Text("本地存储"), footer: Text("只清理服务器上还有的内容，再次打开时需要联网。")) {
                    row(.attachments, Text("清理附件缓存"), bytes: info.attachmentBytes)
                    if app.settings.syncWindowDays != nil || info.reclaimableDbBytes > 0 {
                        row(.bodies, Text("清理同步范围外的正文"), bytes: info.olderBodyBytes + info.reclaimableDbBytes)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(Motion.standard, value: info)
        .task(id: Cause(revision: app.mailRevision, days: app.settings.syncWindowDays)) {
            if let found = try? await app.core.storageInfo(account.id) { info = found }
        }
    }

    private struct Cause: Hashable {
        var revision: Int
        var days: Int?
    }

    private func row(_ part: Part, _ title: Text, bytes: Int) -> some View {
        let isEmpty = bytes == 0
        return Button { clear(part) } label: {
            Cell(title.foregroundStyle(isEmpty ? .ink4 : .brandText)) {
                if running == part { ProgressView() } else { CellValue(isEmpty ? Text("无") : Text(verbatim: Self.size(bytes)), mark: .none) }
            }
        }
        .buttonStyle(.cell)
        .disabled(isEmpty || running != nil)
    }

    private func clear(_ part: Part) {
        running = part
        app.attempt {
            defer { running = nil }
            let done = try await app.core.clearStorage(account.id, olderBodies: part == .bodies)
            info = try? await app.core.storageInfo(account.id)
            if done.reclaimedBytes > 0 {
                app.toasts.show("已释放 \(Self.size(done.reclaimedBytes))", icon: "internaldrive")
            } else if done.attachments + done.bodies > 0 {
                app.toasts.show("已清理", icon: "internaldrive")
            } else {
                app.toasts.show("没有可以清理的内容", icon: "internaldrive")
            }
        }
    }

    private static func size(_ bytes: Int) -> String { bytes.formatted(.byteCount(style: .file)) }
}
