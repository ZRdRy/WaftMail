import Foundation

/// The formats that apply to whole lines.
nonisolated enum LineFormat: Hashable, Sendable {
    case heading(Int), body, quote, bullets, numbers, code

    func isOn(_ style: LineStyle) -> Bool {
        switch self {
        case .heading(let level): style.kind == .heading(level)
        case .body: style.kind == .text && !style.boxes.contains { $0.kind != .plain }
        case .quote: style.isQuote
        case .bullets: style.list?.kind == .bullets
        case .numbers: if case .numbers = style.list?.kind { true } else { false }
        case .code: style.isCode
        }
    }

    /// Turns the format on for the lines in `range`, or off when all of them have it.
    func toggled(in lines: [LineStyle], _ range: Range<Int>) -> [LineStyle] {
        var lines = lines
        let targets = range.filter { lines[$0].kind.isText }
        guard !targets.isEmpty else { return lines }
        if self == .body || targets.allSatisfy({ isOn(lines[$0]) }) {
            for index in targets { lines[index] = turnedOff(lines[index]) }
        } else {
            turnOn(for: targets, in: &lines)
        }
        return Self.separated(lines)
    }

    private func turnedOff(_ line: LineStyle) -> LineStyle {
        switch self {
        case .body: line.plain
        case .quote: line.withoutInnermostQuote
        case .heading, .bullets, .numbers, .code: line.withoutBlock
        }
    }

    private func turnOn(for targets: [Int], in lines: inout [LineStyle]) {
        switch self {
        case .body:
            return
        case .heading(let level):
            for index in targets {
                let line = lines[index].withoutBlock
                lines[index] = line
                lines[index].kind = .heading(level)
                lines[index].tag = (line.tag ?? .div).renamed("h\(level)")
            }
        case .quote:
            let quote = RichBox.quote()
            let depth = targets.map { lines[$0].boxes.prefix { $0.kind == .plain }.count }.min() ?? 0
            for index in targets where !lines[index].isQuote { lines[index].boxes.insert(quote, at: depth) }
        case .code:
            let code = RichBox.code()
            for index in targets {
                lines[index] = lines[index].withoutBlock
                lines[index].boxes.append(code)
                lines[index].tag = nil
                lines[index].filler = .none
            }
        case .bullets, .numbers:
            turnOnList(for: targets, in: &lines)
        }
    }

    private func turnOnList(for targets: [Int], in lines: inout [LineStyle]) {
        let new = self == .bullets ? RichBox.bullets() : RichBox.numbers()
        // The lines join a list of the same kind right above or below them.
        func neighbour(_ index: Int, of line: LineStyle) -> RichBox? {
            guard lines.indices.contains(index), isOn(lines[index]), let position = lines[index].boxes.lastIndex(where: \.kind.isList) else { return nil }
            return lines[index].boxes[..<position].map(\.id) == line.boxes.map(\.id) ? lines[index].boxes[position] : nil
        }
        for index in targets {
            if let position = lines[index].boxes.lastIndex(where: \.kind.isList), !lines[index].isCode {
                // Another kind of list: its entries stay entries.
                let old = lines[index].boxes[position].id
                for other in lines.indices where targets.contains(other) {
                    if let place = lines[other].boxes.firstIndex(where: { $0.id == old }) { lines[other].boxes[place] = new }
                }
                continue
            }
            var line = lines[index].withoutBlock
            let list = neighbour(index - 1, of: line) ?? neighbour(index + 1, of: line) ?? new
            line.boxes += [list, .item()]
            if line.tag?.open == "<div>" { line.tag = nil }
            lines[index] = line
        }
    }

    // MARK: Return and backspace

    /// The two lines a line becomes when it is split.
    static func split(_ line: LineStyle, isUpperEmpty: Bool, isLowerEmpty: Bool) -> (upper: LineStyle, lower: LineStyle) {
        var upper = line, lower = line
        lower.filler = line.isCode ? .none : .whenEmpty
        if upper.filler == .always || isUpperEmpty && !line.isCode { upper.filler = .whenEmpty }
        if let item = lower.boxes.lastIndex(where: { $0.kind == .item }), !line.isCode {
            lower.boxes[item].id = RichBox.item().id
            lower.boxes[item].tag = .named("li")
        }
        // The line after a heading is text again.
        if case .heading = line.kind {
            if isLowerEmpty {
                lower.kind = .text
                lower.tag = .div
            } else if isUpperEmpty {
                upper.kind = .text
                upper.tag = .div
            }
        }
        return (upper, lower)
    }

    /// Whether return in this empty line ends its list, quote or code instead of adding a line.
    static func leavesOnReturn(_ line: LineStyle, next: LineStyle?) -> Bool {
        if line.isCode { return next?.boxes.last?.id != line.boxes.last?.id }
        return line.list != nil || line.isQuote
    }

    /// The line without the innermost thing that sets it apart: what backspace at its beginning
    /// takes away. `nil` when there is nothing left to take.
    static func outdented(_ line: LineStyle, isFirstOfItem: Bool) -> LineStyle? {
        if case .heading = line.kind { return line.withoutBlock }
        if line.isCode { return line.withoutBlock }
        guard let last = line.boxes.lastIndex(where: { $0.kind != .plain }) else { return nil }
        if line.boxes[last].kind == .quote { return line.withoutInnermostQuote }
        return isFirstOfItem ? line.withoutBlock : nil
    }

    /// Gives lists and quotes that another line now interrupts an identity of their own, so that
    /// each counts and is written by itself.
    static func separated(_ lines: [LineStyle]) -> [LineStyle] {
        var lines = lines
        var seen: Set<Int> = []
        var renamed: [Int: Int] = [:]
        var open: [Int] = []
        for index in lines.indices {
            var path: [Int] = []
            for depth in lines[index].boxes.indices {
                let original = lines[index].boxes[depth].id
                var id = renamed[original] ?? original
                let continues = depth < open.count && open[depth] == id && path.count == depth && path == Array(open[..<depth])
                if !continues, seen.contains(id) {
                    id = Int.random(in: 1...Int.max)
                    renamed[original] = id
                }
                seen.insert(id)
                lines[index].boxes[depth].id = id
                path.append(id)
            }
            open = path
        }
        return lines
    }
}

nonisolated extension LineStyle {
    /// The list the line is an entry of.
    var list: RichBox? { isCode ? nil : boxes.last { $0.kind.isList } }

    /// Text without any format.
    var plain: LineStyle {
        var line = withoutBlock
        line.boxes.removeAll { $0.kind != .plain }
        return line
    }

    /// Without heading, list or code. A list inside another list steps out by one.
    var withoutBlock: LineStyle {
        var line = self
        if case .heading = kind {
            line.kind = .text
            line.tag = tag?.renamed("div")
        } else if isCode {
            line.boxes.removeLast()
            line.tag = .div
            line.filler = .whenEmpty
        } else if let position = boxes.lastIndex(where: \.kind.isList) {
            line.boxes.removeSubrange(position...)
            // Inside an outer entry, the line becomes one of its neighbours.
            if let item = line.boxes.last, item.kind == .item { line.boxes[line.boxes.count - 1] = .item() }
            if line.tag == nil, line.boxes.last?.kind != .item { line.tag = .div }
        }
        return line
    }

    var withoutInnermostQuote: LineStyle {
        guard let position = boxes.lastIndex(where: { $0.kind == .quote }) else { return self }
        var line = self
        line.boxes.remove(at: position)
        if line.tag == nil, line.boxes.last?.kind != .item, !line.isCode { line.tag = .div }
        return line
    }
}

nonisolated extension RichTag {
    /// The same tag with another name. It keeps its style, like the alignment.
    func renamed(_ name: String) -> RichTag {
        let tree = HTMLTree(open)
        guard let id = tree.top.first else { return .named(name) }
        let kept = tree.attributes(of: id).filter { $0.name == "style" || $0.name == "align" || $0.name == "dir" }
        return RichTag(open: HTMLTree.tag(name, kept), close: "</\(name)>")
    }
}
