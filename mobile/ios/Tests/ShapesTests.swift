import SwiftUI
import Testing
import UIKit
@testable import Waft

/// How pages lie on displays that are wider than a phone's, or folded.
@MainActor struct ShapesTests {
    private static let phone = CGSize(width: 402, height: 874)
    private static let tablet = CGSize(width: 1376, height: 1032)
    /// An iPhone Duo: closed, open, and open the other way round.
    private static let closed = CGSize(width: 466, height: 678), open = CGSize(width: 951, height: 669), tall = CGSize(width: 669, height: 951)
    private static let book = Fold(frame: CGRect(x: 455.5, y: 0, width: 40, height: 669), isBent: true)
    private static let laptop = Fold(frame: CGRect(x: 0, y: 455.5, width: 669, height: 40), isBent: true)

    // MARK: The first page

    @Test(arguments: [(phone, nil), (tablet, nil), (closed, nil), (open, Fold(frame: book.frame, isBent: false)), (open, book), (tall, laptop)])
    func theMarkBeginsWhereTheLaunchScreenHasIt(display: CGSize, fold: Fold?) {
        let plan = WelcomePlan(display: display, fold: fold, hasWay: false)
        #expect(plan.mark == CGPoint(x: display.width / 2, y: display.height * WelcomeMark.middle))
    }

    @Test(arguments: [phone, tablet, closed, tall])
    func theMarkStaysAboveTheButtonsOnAFlatDisplay(display: CGSize) {
        let plan = WelcomePlan(display: display, fold: nil, hasWay: true)
        #expect(plan.mark == WelcomePlan(display: display, fold: nil, hasWay: false).mark)
        #expect(plan.way == nil)
        #expect(plan.wayWidth <= 400 && plan.wayWidth <= display.width - 56)
    }

    @Test func aBookHasTheMarkOnTheLeftAndTheButtonsOnTheRight() throws {
        let plan = WelcomePlan(display: Self.open, fold: Self.book, hasWay: true)
        let way = try #require(plan.way)
        #expect(plan.mark.x + plan.wordsWidth / 2 <= Self.book.frame.minX)
        #expect(way - plan.wayWidth / 2 >= Self.book.frame.maxX)
        #expect(way + plan.wayWidth / 2 <= Self.open.width)
    }

    @Test func aLowDisplayHasThemBesideEachOther() throws {
        let display = CGSize(width: 678, height: 466)
        let plan = WelcomePlan(display: display, fold: nil, hasWay: true)
        let way = try #require(plan.way)
        #expect(plan.mark.x < display.width / 2)
        #expect(way - plan.wayWidth / 2 > display.width / 2)
    }

    @Test func aLaptopHasTheMarkOnItsUpperHalf() {
        let plan = WelcomePlan(display: Self.tall, fold: Self.laptop, hasWay: true)
        #expect(plan.mark.y < Self.laptop.frame.minY / 2 + 1)
        #expect(plan.way == nil)
    }

    // MARK: The panels of the keyboard

    /// Where the cells of a panel come to lie, across.
    private func cells(_ columns: Int, width: CGFloat, gap: ClosedRange<CGFloat>?) throws -> [CGRect] {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: width, height: 200)
        var frames = [CGRect](repeating: .zero, count: columns)
        window.rootViewController = UIHostingController(rootView: PanelCells(columns: columns, rows: [.share(1)], gap: gap) {
            ForEach(0..<columns, id: \.self) { cell in
                Color.clear.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frames[cell] = $0 }
            }
        }.ignoresSafeArea())
        window.isHidden = false
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        return frames
    }

    @Test func aFoldHasAsManyCellsOnItsLeftAsOnItsRight() throws {
        let gap: ClosedRange<CGFloat> = 443.5...483.5
        let cells = try cells(6, width: 927, gap: gap)
        #expect(cells[2].maxX <= gap.lowerBound + 0.5)
        #expect(cells[3].minX >= gap.upperBound - 0.5)
        #expect(abs(cells[5].maxX - 927) < 0.5)
        #expect(cells.allSatisfy { $0.width > 100 })
    }

    @Test func withoutAFoldAllCellsAreAlike() throws {
        for gap in [nil, 443.5...483.5] as [ClosedRange<CGFloat>?] {
            // Three columns cannot leave out the middle.
            let cells = try cells(3, width: 927, gap: gap)
            #expect(cells.allSatisfy { abs($0.width - cells[0].width) < 1 })
        }
    }

    @Test func aPanelOnlySpreadsOnAWideDisplay() {
        #expect(!PanelSpread(width: 402, fold: nil).isWide)
        #expect(!PanelSpread(width: 669, fold: Self.laptop).isWide)
        #expect(PanelSpread(width: 951, fold: Fold(frame: Self.book.frame, isBent: false)) == PanelSpread(width: 951, fold: nil))
        #expect(PanelSpread(width: 951, fold: Self.book).gap == 455.5...495.5)
    }

    // MARK: Sheets

    /// The clock at either side of the outer display, as the top of a sheet sees it that begins so far down.
    @Test(arguments: [(116, 76), (169, 76), (170, 0), (309, 0)])
    func theButtonsOfATallSheetStandBesideTheClock(top: CGFloat, taken: CGFloat) {
        let header = CGSize(width: 450, height: 72), clock = CGRect(x: 374, y: -top, width: 84, height: 170)
        #expect(GeometryProxy.taken(from: header, by: [clock]) == EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: taken))
        #expect(GeometryProxy.taken(from: header, by: [clock.offsetBy(dx: -382, dy: 0)]) == EdgeInsets(top: 0, leading: taken, bottom: 0, trailing: 0))
    }

    @Test func aCameraInTheMiddleTakesNothingFromASheet() {
        let header = CGSize(width: 450, height: 72)
        for frame in [CGRect(x: 200, y: 20, width: 58, height: 37), CGRect(x: -8, y: -4, width: 466, height: 40)] {
            #expect(GeometryProxy.taken(from: header, by: [frame]) == EdgeInsets())
        }
        #expect(GeometryProxy.taken(from: header, by: []) == EdgeInsets())
    }

    /// With a keyboard, or on a phone held sideways, there may be less room than a sheet needs.
    @Test(arguments: [200, 700] as [CGFloat])
    func aFittedSheetBeginsAtItsTopHoweverLittleRoomThereIs(room: CGFloat) throws {
        var top: CGFloat?
        let window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: room)
        window.rootViewController = UIHostingController(rootView: Color.clear.frame(height: 500)
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { top = $0 }
            .fittedSheet()
            .ignoresSafeArea())
        window.isHidden = false
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        #expect(abs(try #require(top)) < 0.5)
    }

    // MARK: Pages that go on where they were

    private final class List: UIViewController, UICollectionViewDataSource {
        let height: CGFloat
        private(set) var list: UICollectionView!

        init(height: CGFloat) {
            self.height = height
            super.init(nibName: nil, bundle: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        override func viewDidLoad() {
            let row = NSCollectionLayoutItem(layoutSize: .init(widthDimension: .fractionalWidth(1), heightDimension: .absolute(height)))
            let rows = NSCollectionLayoutGroup.vertical(layoutSize: .init(widthDimension: .fractionalWidth(1), heightDimension: .absolute(height)), subitems: [row])
            list = UICollectionView(frame: view.bounds, collectionViewLayout: UICollectionViewCompositionalLayout(section: .init(group: rows)))
            list.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            list.register(UICollectionViewCell.self, forCellWithReuseIdentifier: "row")
            list.dataSource = self
            view.addSubview(list)
        }

        func collectionView(_ list: UICollectionView, numberOfItemsInSection section: Int) -> Int { 60 }

        func collectionView(_ list: UICollectionView, cellForItemAt row: IndexPath) -> UICollectionViewCell {
            list.dequeueReusableCell(withReuseIdentifier: "row", for: row)
        }

        /// The row at the upper edge, and how far it is scrolled past it.
        var top: (row: Int, above: CGFloat) {
            let edge = list.contentOffset.y + list.adjustedContentInset.top
            return (Int(edge / height), edge.truncatingRemainder(dividingBy: height))
        }
    }

    private func shown(_ page: List) throws -> UIWindow {
        let window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        window.rootViewController = page
        window.isHidden = false
        window.layoutIfNeeded()
        return window
    }

    @Test func aListThatIsDrawnAnewGoesOnAtTheSameRow() async throws {
        let place = ScrollPlace(), narrow = List(height: 100), wide = List(height: 70)
        let window = try shown(narrow)
        defer { window.isHidden = true }
        place.follow(narrow.list)
        narrow.list.contentOffset.y = 1230 - narrow.list.adjustedContentInset.top
        narrow.list.layoutIfNeeded()
        place.remember()

        window.rootViewController = wide
        window.layoutIfNeeded()
        place.follow(wide.list)
        // The system says that nothing scrolls while the new list still stands at its top.
        place.remember()
        try await Task.sleep(for: .milliseconds(50))
        #expect(wide.top.row == 12)
        #expect(abs(wide.top.above - 30) < 1)
    }

    @Test func aListAtItsTopStaysThere() async throws {
        let place = ScrollPlace(), first = List(height: 100), second = List(height: 70)
        let window = try shown(first)
        defer { window.isHidden = true }
        place.follow(first.list)
        first.list.contentOffset.y = 400
        first.list.layoutIfNeeded()
        place.remember()
        first.list.contentOffset.y = -first.list.adjustedContentInset.top
        place.remember()

        window.rootViewController = second
        window.layoutIfNeeded()
        place.follow(second.list)
        try await Task.sleep(for: .milliseconds(50))
        #expect(second.top == (0, 0))
    }

    // MARK: Words

    @Test func anIPadIsNotCalledAPhone() throws {
        let words = String(localized: "手机没有联网")
        #expect(words.contains("iPad") == (UIDevice.current.userInterfaceIdiom == .pad), "\(words)")
    }
}
