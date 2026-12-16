import CryptoKit
import Foundation

@main
struct Checks {
  static func main() throws {
    func check(_ condition: Bool) { if !condition { fatalError() } }
    func refuses(_ body: () throws -> Void) {
      do {
        try body()
        fatalError("must refuse")
      } catch {}
    }
    for tag in ["v0.14.24", "v0.15.0"] { check(try permitted(tag, after: "v0.14.23")) }
    for tag in ["v0.14.23", "v0.14.22", "v0.16.0", "v1.0.0"] {
      check(try !permitted(tag, after: "v0.14.23"))
    }
    for tag in ["v0.15.0-rc1", "v0.015.0", "../v0.15.0"] { refuses { _ = try version(tag) } }
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: dir) }
    try reserve(dir, day: "2026-12-16")
    refuses { try reserve(dir, day: "2026-12-16") }
    try reserve(dir, day: "2026-12-17")
    let bytes = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
    let zip = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[2]))
    _ = try verifyPackage(bytes, archive: zip, tag: "v0.14.24")
    refuses { _ = try verifyPackage(bytes, archive: zip + Data([0]), tag: "v0.14.24") }
    refuses { _ = try verifyPackage(bytes, archive: zip, tag: "v0.14.25") }
    let key = Curve25519.Signing.PrivateKey()
    let signature = try key.signature(for: bytes)
    check(key.publicKey.isValidSignature(signature, for: bytes))
    print(
      "PASS version ceiling, daily reservation, workflow manifest, ZIP, tag, throwaway signature")
  }
}
