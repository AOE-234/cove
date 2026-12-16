import AppKit
import PDFKit

let args = CommandLine.arguments
guard args.count == 4, let number = Int(args[2]), number > 0 else {
    fputs("usage: pdfkit-render file.pdf page-number output.png\n", stderr)
    exit(2)
}
guard let document = PDFDocument(url: URL(fileURLWithPath: args[1])),
      let page = document.page(at: number - 1) else {
    fputs("Cannot open PDF page\n", stderr)
    exit(1)
}
let bounds = page.bounds(for: .cropBox)
let sideways = page.rotation % 180 != 0
let width = Int(ceil((sideways ? bounds.height : bounds.width) * 2))
let height = Int(ceil((sideways ? bounds.width : bounds.height) * 2))
let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                        bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
context.setFillColor(gray: 1, alpha: 1)
context.fill(CGRect(x: 0, y: 0, width: width, height: height))
context.scaleBy(x: 2, y: 2)
page.draw(with: .cropBox, to: context)
let bitmap = NSBitmapImageRep(cgImage: context.makeImage()!)
try bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[3]), options: .withoutOverwriting)
for annotation in page.annotations {
    let color: NSColor? = annotation.color
    let rgb = color?.usingColorSpace(.sRGB)
    let components = rgb.map { [$0.redComponent, $0.greenComponent, $0.blueComponent] }
    print(annotation.type ?? "?", components?.description ?? "none", NSStringFromRect(annotation.bounds))
}
