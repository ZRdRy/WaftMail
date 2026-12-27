import Observation
import SwiftUI

/// The mark beside a sender's name: blue once their domain is proven, red or amber when
/// something is wrong with the mail, grey until more is known. Opens the whole check.
struct SenderBadge: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail
    let verdict: SecurityAnalysis?

    var body: some View {
        let mark = mark
        Button { app.router.present(.security(message)) } label: {
            Image(systemName: mark.icon)
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(mark.color)
                .contentTransition(.symbolEffect(.replace))
                .contentShape(.rect.inset(by: -14))
        }
        .buttonStyle(.plain)
        .animation(.easeOut(duration: 0.2), value: mark.icon)
        .accessibilityLabel(mark.name)
        .accessibilityHint("查看发件人安全检查")
        .task(id: verdict?.riskLevel) { await SenderProofs.shared.look(at: message, verdict: verdict, in: app) }
    }

    private var mark: (icon: String, color: Color, name: LocalizedStringKey) {
        switch verdict?.riskLevel {
        case "danger": ("exclamationmark.shield", .danger, "高危钓鱼风险")
        case "caution": ("exclamationmark.shield", .amber, "需谨慎核实")
        default:
            switch SenderProofs.shared.proof(of: message) {
            case .providerDmarcPass, .alignedDkimPass: ("checkmark.seal", .brand, "发件域已验证")
            case .providerDmarcFail, .unknown, nil: ("checkmark.seal", .ink4, "发件身份未验证")
            }
        }
    }
}

/// What the mail code found out about senders while the app runs. A proof stands for one
/// version of a message.
@Observable
final class SenderProofs {
    static let shared = SenderProofs()

    private var proofs: [String: SenderDomainAuth] = [:]
    @ObservationIgnored private var asked: Set<String> = []

    func proof(of message: MessageDetail) -> SenderDomainAuth? { proofs[Self.key(message)] }

    /// Only Gmail and Outlook hand out what a proof needs, the original message. It is fetched
    /// for suspicious mail, and for other mail when it is small.
    func look(at message: MessageDetail, verdict: SecurityAnalysis?, in app: AppModel) async {
        guard let verdict, !app.isOffline, !asked.contains(Self.key(message)), let account = app.account(message.accountId),
              account.authMethod == .oauth, account.provider == .gmail || account.provider == .outlook,
              verdict.riskLevel != "safe" || message.attachments.reduce(0, { $0 + $1.size }) < 2 << 20 else { return }
        // Mail that is only passed by is not worth a request.
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled, asked.insert(Self.key(message)).inserted else { return }
        guard let proof = try? await app.core.verifySender(message.id) else { return }
        proofs[Self.key(message)] = proof
    }

    private static func key(_ message: MessageDetail) -> String { "\(message.id)/\(message.bodyVersion ?? 0)/\(message.from.email)" }
}
