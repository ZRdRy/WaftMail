import SwiftUI

/// The minute between "connect" and the first mail, step by step.
struct ConnectingPage: View {
    var model: AddMailboxModel
    @State private var isSlow = false

    private let steps: [(AddMailboxModel.Step, LocalizedStringResource)] = [
        (.servers, "找到收发服务器"), (.login, "登录"), (.folders, "读取文件夹"), (.receiving, "开始收信"),
    ]

    var body: some View {
        SheetPage(Text("正在连接")) {
            Envelope(width: 140, drift: .floating, paper: Color(0xffffff, 0xdfe9ff)).padding(.top, 70)
            VStack(alignment: .leading, spacing: 0) {
                ForEach(steps, id: \.0) { step, name in
                    let state: StepMark.State = model.step > step ? .done : model.step == step ? .active : .waiting
                    HStack(spacing: 13) {
                        StepMark(state: state)
                        Text(name).font(17).foregroundStyle(state == .waiting ? .ink4 : .ink)
                    }
                    .padding(.vertical, 9)
                    .accessibilityElement(children: .combine)
                    .accessibilityValue(state == .done ? Text("已完成") : state == .active ? Text("正在进行") : Text("还没开始"))
                }
            }
            .padding(.top, 46)
            Text("服务器回应得慢，再等一下…")
                .font(14)
                .foregroundStyle(.ink3)
                .padding(.top, 26)
                .opacity(isSlow ? 1 : 0)
                .accessibilityHidden(!isSlow)
        }
        // Once the mailbox is in, there is nothing left to turn away from.
        .navigationBarBackButtonHidden(model.step > .login)
        // The page of the web sign-in lies over this one; time only counts once it is gone.
        .task(id: Waiting(step: model.step, isOnWeb: WebSignIn.shared.page != nil)) {
            withAnimation { isSlow = false }
            guard model.step < .folders, WebSignIn.shared.page == nil else { return }
            try? await Task.sleep(for: .seconds(8))
            if !Task.isCancelled { withAnimation { isSlow = true } }
        }
    }

    private struct Waiting: Equatable {
        var step: AddMailboxModel.Step
        var isOnWeb: Bool
    }
}

/// The circle in front of a step: empty, turning, or done.
private struct StepMark: View {
    enum State { case waiting, active, done }

    var state: State

    var body: some View {
        ZStack {
            Circle().strokeBorder(state == .waiting ? Color.wash2 : .brandSoft, lineWidth: 2).opacity(state == .done ? 0 : 1)
            if state == .active { TurningArc() }
            Circle()
                .fill(.positive)
                .overlay { Image(systemName: "checkmark").font(.system(size: 12, weight: .heavy)).foregroundStyle(.white) }
                .scaleEffect(state == .done ? 1 : 0.6)
                .opacity(state == .done ? 1 : 0)
        }
        .frame(width: 25, height: 25)
    }
}

private struct TurningArc: View {
    @State private var isTurning = false

    var body: some View {
        Circle()
            .inset(by: 1)
            .trim(from: 0, to: 0.27)
            .stroke(.brand, style: StrokeStyle(lineWidth: 2, lineCap: .round))
            .rotationEffect(.degrees(isTurning ? 360 : 0))
            .animation(.linear(duration: 0.8).repeatForever(autoreverses: false), value: isTurning)
            .onAppear { isTurning = true }
    }
}
