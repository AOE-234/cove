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
func stop(_ message: String) -> Never {
    fputs("\(message)\n", stderr)
    exit(1)
}
guard let space = CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                        bytesPerRow: 0, space: space,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
else { stop("Cannot make a \(width) by \(height) picture") }
context.setFillColor(gray: 1, alpha: 1)
context.fill(CGRect(x: 0, y: 0, width: width, height: height))
context.scaleBy(x: 2, y: 2)
page.draw(with: .cropBox, to: context)
guard let image = context.makeImage(),
      let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
else { stop("Cannot turn the page into a PNG") }
do {
    try png.write(to: URL(fileURLWithPath: args[3]), options: .withoutOverwriting)
} catch {
    stop("Cannot write \(args[3]): \(error.localizedDescription)")
}
for annotation in page.annotations {
    let color: NSColor? = annotation.color
    let rgb = color?.usingColorSpace(.sRGB)
    let components = rgb.map { [$0.redComponent, $0.greenComponent, $0.blueComponent] }
    print(annotation.type ?? "?", components?.description ?? "none", NSStringFromRect(annotation.bounds))
}
