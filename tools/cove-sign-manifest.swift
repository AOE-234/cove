// Compile with swiftc -parse-as-library -O tools/cove-sign-manifest.swift -o cove-sign-manifest
// Install the signed executable beside work/. Never grant an interpreter the Keychain ACL.
import CryptoKit
import Foundation
import Security

enum Refusal: Error { case invalidRelease, verificationFailed, alreadySignedToday, keyUnavailable }
let repository = "AOE-234/cove"

func version(_ tag: String) throws -> [Int] {
  guard tag.first == "v" else { throw Refusal.invalidRelease }
  let parts = tag.dropFirst().components(separatedBy: ".")
  guard parts.count == 3 else { throw Refusal.invalidRelease }
  return try parts.map {
    guard let n = Int($0), (0...999999).contains(n), String(n) == $0 else {
      throw Refusal.invalidRelease
    }
    return n
  }
}

func permitted(_ tag: String, after previous: String) throws -> Bool {
  let old = try version(previous)
  let new = try version(tag)
  return old.lexicographicallyPrecedes(new) && new[0] == old[0] && new[1] <= old[1] + 1
}

func verifyPackage(_ bytes: Data, archive: Data, tag: String) throws -> String {
  let hash = SHA256.hash(data: archive).map { String(format: "%02x", $0) }.joined()
  let v = String(tag.dropFirst())
  guard let m = try JSONSerialization.jsonObject(with: bytes) as? [String: Any],
    m["tag"] as? String == tag, m["version"] as? String == v,
    m["channel"] as? String == "stable", m["arch"] as? String == "arm64",
    m["bundle"] as? String == "io.github.aoe234.cove",
    m["zip"] as? String == "Cove-\(v)-arm64.zip",
    m["length"] as? Int == archive.count, m["sha256"] as? String == hash,
    let expiry = m["expires"] as? Int, expiry > Int(Date().timeIntervalSince1970),
    let signer = m["signer"] as? String, signer.count == 64, signer.allSatisfy(\.isHexDigit)
  else { throw Refusal.verificationFailed }
  return hash
}

func gh(_ directory: URL, _ args: [String]) throws -> Data {
  let process = Process()
  let pipe = Pipe()
  process.executableURL = URL(fileURLWithPath: "/opt/homebrew/bin/gh")
  process.currentDirectoryURL = directory
  process.environment = [
    "PATH": "/usr/bin:/bin:/opt/homebrew/bin",
    "HOME": FileManager.default.homeDirectoryForCurrentUser.path,
    "GH_HOST": "github.com", "GH_PROMPT_DISABLED": "1", "GH_NO_UPDATE_NOTIFIER": "1",
  ]
  process.arguments = args + ["--repo", repository]
  process.standardOutput = pipe
  try process.run()
  let data = pipe.fileHandleForReading.readDataToEndOfFile()
  process.waitUntilExit()
  guard process.terminationStatus == 0 else { throw Refusal.verificationFailed }
  return data
}

func sign(_ bytes: Data) throws -> Data {
  var result: CFTypeRef?
  let query: [CFString: Any] = [
    kSecClass: kSecClassGenericPassword, kSecAttrService: "Cove Release Manifest",
    kSecAttrAccount: "ed25519-primary", kSecMatchLimit: kSecMatchLimitOne, kSecReturnData: true,
  ]
  guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
    let raw = result as? Data, raw.count == 32
  else { throw Refusal.keyUnavailable }
  let key = try Curve25519.Signing.PrivateKey(rawRepresentation: raw)
  return try key.signature(for: bytes)
}

func reserve(_ directory: URL, day: String) throws {
  let path = directory.appendingPathComponent("overnight-" + day)
  guard files.createFileIfAbsent(path) else { throw Refusal.alreadySignedToday }
}
private let files = FileManager.default
extension FileManager {
  func createFileIfAbsent(_ url: URL) -> Bool {
    let fd = open(url.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
    guard fd >= 0 else { return false }
    close(fd)
    return true
  }
}

#if !SIGNER_TEST
  @main
  struct SignRelease {
    static func main() throws {
      umask(0o077)
      let args = CommandLine.arguments
      guard args.count == 4, ["manual", "overnight"].contains(args[3]),
        args[2].count == 40, args[2].allSatisfy(\.isHexDigit),
        let executable = Bundle.main.executableURL
      else { throw Refusal.invalidRelease }
      let tag = args[1]
      let commit = args[2]
      let mode = args[3]
      _ = try version(tag)
      let work = executable.resolvingSymlinksInPath().deletingLastPathComponent()
        .appendingPathComponent("work")
      try files.createDirectory(at: work, withIntermediateDirectories: true)
      let scratch = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      try files.createDirectory(at: scratch, withIntermediateDirectories: false)
      defer { try? files.removeItem(at: scratch) }
      func checkDraft() throws {
        let latest = try gh(scratch, ["release", "view", "--json", "tagName"])
        let draft = try gh(
          scratch, ["release", "view", tag, "--json", "tagName,isDraft,isPrerelease"])
        guard let previous = try JSONSerialization.jsonObject(with: latest) as? [String: String],
          let previousTag = previous["tagName"], try permitted(tag, after: previousTag),
          let item = try JSONSerialization.jsonObject(with: draft) as? [String: Any],
          item["tagName"] as? String == tag, item["isDraft"] as? Bool == true,
          item["isPrerelease"] as? Bool == false
        else { throw Refusal.invalidRelease }
      }
      try checkDraft()
      let name = "Cove-\(tag.dropFirst())-arm64"
      let manifest = "cove-update.json"
      for file in [manifest, name + ".zip", name + ".dmg"] {
        _ = try gh(scratch, ["release", "download", tag, "--pattern", file])
        _ = try gh(
          scratch,
          [
            "attestation", "verify", file, "--source-ref", "refs/tags/" + tag,
            "--source-digest", commit, "--signer-workflow",
            "AOE-234/cove/.github/workflows/release.yml",
            "--deny-self-hosted-runners",
          ])
      }
      let bytes = try Data(contentsOf: scratch.appendingPathComponent(manifest))
      let archive = try Data(
        contentsOf: scratch.appendingPathComponent(name + ".zip"), options: .mappedIfSafe)
      let hash = try verifyPackage(bytes, archive: archive, tag: tag)
      try checkDraft()
      let stamp = ISO8601DateFormatter().string(from: Date())
      let day = String(stamp.prefix(10))
      if mode == "overnight" { try reserve(work, day: day) }
      let log = work.appendingPathComponent("release-signatures.log")
      let fd = open(log.path, O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW, 0o600)
      guard fd >= 0 else { throw Refusal.verificationFailed }
      let output = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
      let signature = try sign(bytes)
      let note = "\(stamp) \(tag) \(commit) \(hash) \(mode) parent=\(getppid()) signed\n"
      try output.write(contentsOf: Data(note.utf8))
      try output.synchronize()
      if mode == "overnight" {
        try Data(
          ("Signed \(tag) from \(commit). Check the draft signature before publishing.\n").utf8
        )
        .write(
          to: work.appendingPathComponent("Morning update \(day).txt"), options: .withoutOverwriting
        )
      }
      try signature.write(
        to: scratch.appendingPathComponent(manifest + ".sig"), options: .withoutOverwriting)
      _ = try gh(scratch, ["release", "upload", tag, manifest + ".sig"])
    }
  }
#endif
