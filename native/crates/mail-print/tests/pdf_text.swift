// Prints what PDFKit reads from a PDF: its title, its page count, and each page's text.
//
//   swift tests/pdf_text.swift out.pdf
//
// Output:
//   title: <the document's title, or nothing>
//   pages: <n>
//   --- page 1
//   <the page's text>
//   ...
import Foundation
import PDFKit

let arguments = CommandLine.arguments
guard arguments.count == 2 else {
    FileHandle.standardError.write("usage: swift pdf_text.swift file.pdf\n".data(using: .utf8)!)
    exit(2)
}
guard let document = PDFDocument(url: URL(fileURLWithPath: arguments[1])) else {
    FileHandle.standardError.write("\(arguments[1]) can't be read as a PDF\n".data(using: .utf8)!)
    exit(1)
}
let title = document.documentAttributes?[PDFDocumentAttribute.titleAttribute] as? String ?? ""
print("title: \(title)")
print("pages: \(document.pageCount)")
for index in 0..<document.pageCount {
    print("--- page \(index + 1)")
    print(document.page(at: index)?.string ?? "")
}
