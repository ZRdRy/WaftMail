import SwiftUI

/// How trustworthy a message is, and why.
struct SecuritySheet: View {
    var message: MessageDetail
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var report: SecurityReport?
    @State private var problem: String?

    init(message: MessageDetail) {
        self.message = message
        _report = State(initialValue: message.securityAnalysis.map { SecurityReport(analysis: $0) })
    }

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("发件人安全检查"))
            ScrollView {
                if let report {
                    content(report)
                } else if let problem {
                    VStack(spacing: 0) {
                        BlankState(Text("这次没能检查"), detail: Text(verbatim: problem), isSmall: true)
                        Button("再试一次") { Task { await check() } }.buttonStyle(.wide(.soft)).fixedSize()
                    }
                } else {
                    ProgressView().controlSize(.large).frame(maxWidth: .infinity).padding(.top, 150)
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            if let report, report.risk != .safe, !message.isSpam {
                SheetFooter {
                    Button("移入垃圾邮件") {
                        dismiss()
                        app.mail.spam(message)
                    }
                    .buttonStyle(.wide(.destructive))
                }
            }
        }
        .sheetStyle()
        .presentationDetents([.height(610), .large])
        .task { await check() }
    }

    private func content(_ report: SecurityReport) -> some View {
        VStack(spacing: 0) {
            RiskGauge(score: report.analysis.score, color: report.risk.color)
            Text(report.risk.title).font(22, .bold).foregroundStyle(report.risk.color).padding(.top, 12).accessibilityAddTraits(.isHeader)
            Text(plain: report.advice)
                .font(15)
                .lineSpacing(3)
                .foregroundStyle(.ink2)
                .balanced()
                .padding(EdgeInsets(top: 5, leading: 32, bottom: 20, trailing: 32))
            if !report.findings.isEmpty {
                CellGroup(Text("发现了什么")) {
                    ForEach(report.findings) { finding in
                        Cell(Text(verbatim: CoreText.localized(finding.title)), detail: Text(verbatim: SecurityReport.detail(of: finding)), icon: {
                            CellIcon("exclamationmark.circle", finding.severity == "danger" ? .danger : .amber)
                        })
                    }
                }
            }
            facts(report)
            CellGroup {
                Cell(Text("隐私追踪"), detail: trackers) {
                    Image(systemName: "checkmark.shield").font(.system(size: 21)).foregroundStyle(.positive).accessibilityHidden(true)
                }
            }
            if app.aiEnabled || report.analysis.aiReview != nil {
                SecurityReview(messageId: message.id, review: report.analysis.aiReview) { self.report?.analysis = $0 }
            }
        }
        .padding(.top, 2)
    }

    private func facts(_ report: SecurityReport) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(plain: "发件域 \(report.analysis.domainHealth.domain)")
                .font(13, .semibold)
                .foregroundStyle(.ink2)
                .padding(.horizontal, 16)
                .accessibilityAddTraits(.isHeader)
            HStack(spacing: 8) {
                ForEach(report.facts) { fact in
                    VStack(spacing: 3) {
                        Image(systemName: fact.state.icon).font(.system(size: 20)).foregroundStyle(fact.state.color).frame(height: 24)
                        Text(verbatim: fact.id).font(15, .bold)
                        Text(fact.value).font(13).foregroundStyle(.ink3)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(.sheetCard, in: .rect(cornerRadius: 20, style: .continuous))
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 22)
    }

    private var trackers: Text {
        guard message.trackerCount > 0 else { return Text("这封邮件里没有追踪像素") }
        return app.settings.blockTrackers ? Text("已拦截 \(message.trackerCount) 个追踪像素") : Text("有 \(message.trackerCount) 个追踪像素，没有拦截")
    }

    private func check() async {
        problem = nil
        do {
            var latest = try await app.core.analyzeSecurity(message.id)
            show(latest)
            // The sender's proof is in the original message, the facts of a doubtful domain on the web.
            if let auth = try? await app.core.verifySender(message.id) { report?.auth = auth }
            guard report?.risk != .safe, let fresh = try? await app.core.analyzeSecurity(message.id, refresh: true) else { return }
            let review = latest.aiReview
            latest = fresh
            latest.aiReview = fresh.aiReview ?? review
            show(latest)
        } catch is CancellationError {
        } catch {
            if report == nil { problem = error.localizedDescription }
        }
    }

    private func show(_ analysis: SecurityAnalysis) {
        withAnimation(Motion.standard) { report = SecurityReport(analysis: analysis, auth: report?.auth) }
    }
}

private extension SecurityReport.Fact.State {
    var icon: String {
        switch self {
        case .good: "checkmark.circle"
        case .bad: "xmark.circle"
        case .unknown: "questionmark.circle"
        }
    }

    var color: Color {
        switch self {
        case .good: .positive
        case .bad: .danger
        case .unknown: .ink3
        }
    }
}

/// The score on a half circle.
private struct RiskGauge: View {
    var score: Int
    var color: Color
    @State private var shown = 0.0

    var body: some View {
        ZStack(alignment: .top) {
            arc(1, .wash2)
            if shown > 0 { arc(shown, color) }
            VStack(spacing: 0) {
                Text(score, format: .number).font(42, .bold, design: .rounded).monospacedDigit().frame(height: 46)
                Text("风险分 / 100").font(12.5).foregroundStyle(.ink3)
            }
            .padding(.top, 55)
        }
        .frame(width: 190)
        .onAppear { withAnimation(.spring(response: 0.7, dampingFraction: 1).delay(0.15)) { shown = Double(score) / 100 } }
        .onChange(of: score) { withAnimation(Motion.standard) { shown = Double(score) / 100 } }
        .accessibilityElement(children: .combine)
    }

    private func arc(_ part: Double, _ color: Color) -> some View {
        HalfCircle().trim(from: 0, to: part).stroke(color, style: StrokeStyle(lineWidth: 14.25, lineCap: .round)).frame(width: 190, height: 111)
    }
}

private struct HalfCircle: Shape {
    /// Drawn on a field of 120 × 70.
    func path(in rect: CGRect) -> Path {
        let unit = rect.width / 120
        return Path {
            $0.addArc(center: CGPoint(x: 60 * unit, y: 62 * unit), radius: 48 * unit, startAngle: .degrees(180), endAngle: .degrees(360), clockwise: false)
        }
    }
}

/// A second opinion of the AI service. The risk itself is always judged on the phone.
private struct SecurityReview: View {
    var messageId: String
    var review: AiSecurityReview?
    var onReview: (SecurityAnalysis) -> Void
    @Environment(AppModel.self) private var app
    @State private var isAsking = false

    /// Only one written in the interface's language.
    private var note: String? { review?.language == Launch.language ? review?.note : nil }

    var body: some View {
        CellGroup(footer: Text("只会发送发件域名、脱敏摘录和链接域名。风险等级始终由本机规则判断。")) {
            if let note {
                HStack(alignment: .top, spacing: 12) {
                    CellIcon("sparkles")
                    Text(verbatim: note).font(16).lineSpacing(4).frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
                .transition(.opacity)
            } else {
                Button(action: ask) {
                    Cell(Text(isAsking ? "正在复核…" : "让 AI 再复核一遍").foregroundStyle(.brandText), icon: {
                        if isAsking { ProgressView().frame(width: 30) } else { CellIcon("sparkles") }
                    })
                }
                .buttonStyle(.cell)
                .disabled(isAsking)
            }
        }
    }

    private func ask() {
        app.attempt {
            let config = try await app.core.aiConfig()
            if await ReviewConsent.isGiven(for: config, core: app.core) { return await run() }
            app.toasts.ask(Question(
                title: "将脱敏摘录用于 AI 复核？",
                text: "会发送发件域名、脱敏主题与正文摘录、链接域名和本地规则名称。AI 只提供复核意见。同意后，这个服务以后复核时不再询问。",
                confirm: "开始复核"
            ) {
                app.attempt {
                    try await ReviewConsent.give(for: config, core: app.core)
                    await run()
                }
            })
        }
    }

    private func run() async {
        withAnimation(Motion.quick) { isAsking = true }
        defer { withAnimation(Motion.quick) { isAsking = false } }
        do {
            let analysis = try await app.core.analyzeSecurity(messageId, refresh: true, useAI: true, language: Launch.language)
            Haptic.success()
            withAnimation(Motion.standard) { onReview(analysis) }
        } catch {
            app.toasts.show(error: error)
        }
    }
}
