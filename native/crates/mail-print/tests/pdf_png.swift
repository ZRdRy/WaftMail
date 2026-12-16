// Draws a page of a PDF (on white) to a PNG, `scale` pixels a point, as Preview shows it.
//
//   swift tests/pdf_png.swift in.pdf page-index scale out.png
import AppKit
import Foundation
import PDFKit

let arguments = CommandLine.arguments
guard arguments.count == 5, let document = PDFDocument(url: URL(fileURLWithPath: arguments[1])),
      let index = Int(arguments[2]), let scale = Double(arguments[3]), let page = document.page(at: index) else {
    FileHandle.standardError.write("usage: swift pdf_png.swift in.pdf page-index scale out.png\n".data(using: .utf8)!)
    exit(2)
}
let bounds = page.bounds(for: .mediaBox)
let width = Int((bounds.width * scale).rounded()), height = Int((bounds.height * scale).rounded())
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
context.setFillColor(CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1))
context.fill(CGRect(x: 0, y: 0, width: width, height: height))
context.interpolationQuality = .high
context.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
page.draw(with: .mediaBox, to: context)
let image = context.makeImage()!
let destination = CGImageDestinationCreateWithURL(URL(fileURLWithPath: arguments[4]) as CFURL, "public.png" as CFString, 1, nil)!
CGImageDestinationAddImage(destination, image, nil)
guard CGImageDestinationFinalize(destination) else { exit(1) }
