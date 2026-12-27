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
    for tag in ["v0.14.23", "v0.14.22", "v0.16.0"] {
      check(try !permitted(tag, after: "v0.14.23"))
    }
    check(try permitted("v1.0.0", after: "v0.14.31"))
    for tag in ["v2.0.0", "v1.0.1", "v1.1.0", "v0.14.31", "v0.14.30", "v0.13.0"] {
      check(try !permitted(tag, after: "v0.14.31"))
    }
    for tag in ["v1.0.1", "v1.1.0", "v2.0.0"] { check(try permitted(tag, after: "v1.0.0")) }
    for tag in ["v1.0.0", "v0.14.31", "v0.15.0", "v1.2.0", "v3.0.0"] {
      check(try !permitted(tag, after: "v1.0.0"))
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
    print("PASS version ceiling, daily reservation, workflow manifest, ZIP and tag")
  }
}
