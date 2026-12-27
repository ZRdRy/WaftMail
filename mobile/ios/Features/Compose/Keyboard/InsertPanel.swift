import SwiftUI

/// Texts to use again, the signature and the date.
struct InsertPanel: View {
    var model: ComposeModel
    @Environment(AppModel.self) private var app
    @State private var scrolled = ScrollPosition(idType: String.self)
    @Environment(\.panelSpread) private var spread

    var body: some View {
        if spread.isWide {
            PanelGrid(columns: 2, rows: [.share(1)]) {
                PanelCells(columns: 1, rows: [.fixed(24), .share(1)]) {
                    heading
                    templates
                }
                PanelCells(columns: 1, rows: [.share(1), .share(1)]) {
                    signature
                    date
                }
            }
        } else {
            PanelGrid(columns: 2, rows: [.fixed(24), .share(1), .fixed(58)]) {
                heading.columns(2)
                templates.columns(2)
                signature
                date
            }
        }
    }

    private var heading: some View {
        HStack {
            Text("模板").font(14, .semibold).foregroundStyle(.ink2).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            if !model.editor.isBlank, !app.prefs.templates.isEmpty { save }
        }
        .padding(.horizontal, 6)
    }

    @ViewBuilder private var templates: some View { if app.prefs.templates.isEmpty { empty } else { cards } }

    private var date: some View {
        PanelWideCell(name: Text("今天的日期"), detail: Text(Date.now, format: .dateTime.month(.wide).day()), icon: "calendar") {
            Haptic.tick()
            model.insertDate()
        }
    }

    private var save: some View {
        Button("把正文存为模板") {
            Haptic.tick()
            model.saveAsTemplate()
            if let new = app.prefs.templates.last { withAnimation(Motion.standard) { scrolled.scrollTo(id: new.id, anchor: .trailing) } }
        }
        .font(14.5)
        .foregroundStyle(.brandText)
        .buttonStyle(.pressable)
        .contentShape(.rect.inset(by: -10))
    }

    private var cards: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(app.prefs.templates) { template in
                    Button {
                        Haptic.tick()
                        model.insert(template)
                    } label: { card(template) }
                        .buttonStyle(PanelCellStyle())
                        .frame(width: 168)
                }
            }
            .scrollTargetLayout()
            .padding(.horizontal, spread.isWide ? 0 : 12)
        }
        .scrollPosition($scrolled)
        .scrollIndicators(.hidden)
        // On a phone they go on to the edges of the display.
        .padding(.horizontal, spread.isWide ? 0 : -12)
        .clipShape(.rect(cornerRadius: spread.isWide ? 16 : 0, style: .continuous))
    }

    private func card(_ template: Prefs.Template) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: template.name).font(15.5, .semibold).lineLimit(1)
            // Without its empty lines, more of the text can be seen.
            Text(verbatim: template.text.split(separator: "\n").joined(separator: "\n"))
                .font(13.5).lineSpacing(3).foregroundStyle(.ink2).multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .mask(LinearGradient(stops: [.init(color: .black, location: 0.72), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
        }
        .padding(EdgeInsets(top: 13, leading: 14, bottom: 8, trailing: 14))
        .accessibilityElement(children: .combine)
    }

    private var empty: some View {
        VStack(spacing: 8) {
            Text("常写的话存成模板，下次点一下就能用。").font(14).foregroundStyle(.ink3).balanced()
            if !model.editor.isBlank { save }
        }
        .padding(.horizontal, 20)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PanelCellStyle.ground, in: .rect(cornerRadius: 16, style: .continuous))
    }

    @ViewBuilder private var signature: some View {
        let hasOne = !model.offeredSignature.isEmpty
        PanelWideCell(
            name: Text("签名"), detail: hasOne ? Text(model.isSigned ? "已加上" : "没有加") : Text("这个邮箱还没有签名"), icon: "signature",
            isOn: model.isSigned && hasOne
        ) {
            Haptic.tick()
            guard hasOne else { return model.openSignature() }
            withAnimation(Motion.standard) { model.isSigned.toggle() }
        }
    }
}
