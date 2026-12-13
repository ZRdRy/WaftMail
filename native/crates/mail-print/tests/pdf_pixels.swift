// Draws the first page of a PDF (on white, 1 pixel a point) and prints the colour at each
// point given, in points from the page's top-left corner.
//
//   swift tests/pdf_pixels.swift out.pdf 100,120 300,40
//
// Output: one "r g b" line (0-255) per point.
import AppKit
import Foundation
import PDFKit

let arguments = CommandLine.arguments
guard arguments.count >= 3, let document = PDFDocument(url: URL(fileURLWithPath: arguments[1])),
      let page = document.page(at: 0) else {
    FileHandle.standardError.write("usage: swift pdf_pixels.swift file.pdf x,y...\n".data(using: .utf8)!)
    exit(2)
}
let bounds = page.bounds(for: .mediaBox)
let width = Int(bounds.width.rounded(.up)), height = Int(bounds.height.rounded(.up))
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
context.setFillColor(CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1))
context.fill(CGRect(x: 0, y: 0, width: width, height: height))
page.draw(with: .mediaBox, to: context)
let pixels = context.data!.assumingMemoryBound(to: UInt8.self)
for point in arguments.dropFirst(2) {
    let xy = point.split(separator: ",").map { Int(Double($0)!) }
    // The bitmap's first row is the page's top.
    let offset = (xy[1] * width + xy[0]) * 4
    print("\(pixels[offset]) \(pixels[offset + 1]) \(pixels[offset + 2])")
}
