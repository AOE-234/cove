import AppKit
import CryptoKit
import Foundation
import Security

enum Failure: Error { case invalid, offline, disabled, unavailable }
func require(_ value: Bool) throws { if !value { throw Failure.invalid } }

extension Data {
    var digest: String { SHA256.hash(data: self).map { String(format: "%02x", $0) }.joined() }
}

func numbers(_ text: String, count: Int) throws -> [Int] {
    let parts = text.components(separatedBy: ".")
    try require(parts.count == count)
    return try parts.map {
        guard let n = Int($0), n >= 0, String(n) == $0 else { throw Failure.invalid }
        return n
    }
}

struct Version: Codable, Equatable {
    let version, build: String
    func precedes(_ other: Version) throws -> Bool {
        let v = try numbers(version, count: 3)
        let b = try numbers(build, count: 2)
        let newer = try numbers(other.version, count: 3)
        let next = try numbers(other.build, count: 2)
        return v.lexicographicallyPrecedes(newer) && b.lexicographicallyPrecedes(next)
    }
}

struct Manifest: Codable {
    let version, build, minimum, arch, tag, zip, sha256, bundle, signer, channel: String
    let length, expires: Int
    var release: Version { Version(version: version, build: build) }

    static func verified(_ bytes: Data, _ signature: Data, keys: [Data]) throws -> Manifest {
        try require(keys.contains { key in
            (try? Curve25519.Signing.PublicKey(rawRepresentation: key))?.isValidSignature(signature, for: bytes) == true
        })
        return try JSONDecoder().decode(Self.self, from: bytes)
    }

    func validate(running: Version, installed: Version, fingerprint: String) throws {
        try require(try running.precedes(release))
        try require(try installed.precedes(release))
        try validateDetails(fingerprint: fingerprint)
    }

    func validateDetails(fingerprint: String) throws {
        let os = try numbers(minimum, count: 2)
        try require(ProcessInfo.processInfo.isOperatingSystemAtLeast(.init(majorVersion: os[0], minorVersion: os[1], patchVersion: 0)))
        try require(channel == "stable" && arch == "arm64" && bundle == bundleID &&
                    tag == "v" + version && zip == "Cove-\(version)-arm64.zip" &&
                    signer == fingerprint && expires > Int(Date().timeIntervalSince1970) &&
                    (1...268435456).contains(length))
    }

    func checkArchive(_ data: Data) throws {
        try require(data.count == length && data.digest == sha256)
    }
}

let bundleID = "io.github.aoe234.cove"
let releases = "https://github.com/AOE-234/cove/releases"

func allowed(_ url: URL) -> Bool {
    url.scheme == "https" && url.port == nil && url.user == nil && url.password == nil &&
    ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"].contains(url.host)
}

// A separate ephemeral session for each bounded transfer. Never follow an
// external redirect, reuse cookies or consult a saved HTTP credential.
final class Transfer: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    let limit: Int
    let done = DispatchSemaphore(value: 0)
    var bytes = Data()
    var issue: Failure?
    let clicked: Bool
    let enabled: () -> Bool
    init(_ limit: Int, clicked: Bool, enabled: @escaping () -> Bool) {
        self.limit = limit
        self.clicked = clicked
        self.enabled = enabled
    }

    /// The daily check leaves a phone's connection and Low Data Mode alone. A
    /// check that somebody asked for uses what there is.
    static func settings(clicked: Bool) -> URLSessionConfiguration {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.httpAdditionalHeaders = ["User-Agent": "Cove"]
        config.allowsExpensiveNetworkAccess = clicked
        config.allowsConstrainedNetworkAccess = clicked
        config.timeoutIntervalForResource = 300
        return config
    }

    func get(_ url: URL) throws -> Data {
        try require(allowed(url))
        return try fetch(url)
    }

    func fetch(_ url: URL) throws -> Data {
        guard enabled() else { throw Failure.disabled }
        let session = URLSession(configuration: Self.settings(clicked: clicked), delegate: self, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let task = session.dataTask(with: url)
        task.priority = URLSessionTask.lowPriority
        task.resume()
        while done.wait(timeout: .now() + 0.25) == .timedOut {
            if !enabled() { task.cancel(); throw Failure.disabled }
        }
        if let issue { throw issue }
        return bytes
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        guard let url = request.url, allowed(url), enabled() else {
            issue = .invalid
            completionHandler(nil)
            return
        }
        completionHandler(request)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard data.count <= limit - bytes.count else { issue = .invalid; dataTask.cancel(); return }
        bytes.append(data)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if issue == nil && (error != nil || (task.response as? HTTPURLResponse)?.statusCode != 200) {
            issue = .offline
        }
        done.signal()
    }
}

@discardableResult
func run(_ path: String, _ args: [String]) throws -> String {
    let process = Process(), pipe = Pipe()
    process.executableURL = URL(fileURLWithPath: path)
    process.arguments = args
    process.standardOutput = pipe
    try process.run()
    let output = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    try require(process.terminationStatus == 0)
    return String(decoding: output, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
}

let files = FileManager.default

/// Waits until a file or folder is on the disk, not only on its way there.
func flush(_ url: URL) throws {
    let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
    guard fd >= 0 else { throw Failure.invalid }
    defer { close(fd) }
    try require(fcntl(fd, F_FULLFSYNC) == 0 || fsync(fd) == 0)
}

/// The same for a folder with all in it, before its name takes the place of
/// another's: the exchange must not reach the disk ahead of the new app.
@discardableResult
func flushAll(_ folder: URL) throws -> Int {
    var count = 1
    for name in try files.subpathsOfDirectory(atPath: folder.path) {
        let url = folder.appendingPathComponent(name)
        if try files.attributesOfItem(atPath: url.path)[.type] as? FileAttributeType == .typeSymbolicLink { continue }
        try flush(url)
        count += 1
    }
    try flush(folder)
    return count
}

/// Writes a small file so that a Mac that goes off leaves the old one or the new.
func keep(_ data: Data, at url: URL) throws {
    let next = url.appendingPathExtension("new")
    try data.write(to: next, options: .atomic)
    do {
        try flush(next)
        try require(rename(next.path, url.path) == 0)
    } catch {
        try? files.removeItem(at: next)
        throw error
    }
    try flush(url.deletingLastPathComponent())
}

func hashOfCode(_ code: SecStaticCode) throws -> Data {
    var info: CFDictionary?
    try require(SecCodeCopySigningInformation(code, [], &info) == errSecSuccess)
    guard let hash = (info as? [String: Any])?[kSecCodeInfoUnique as String] as? Data else { throw Failure.invalid }
    return hash
}

func runningHash(_ pid: pid_t) throws -> Data {
    var guest: SecCode?, code: SecStaticCode?
    let attributes = [kSecGuestAttributePid: pid] as CFDictionary
    try require(SecCodeCopyGuestWithAttributes(nil, attributes, [], &guest) == errSecSuccess)
    guard let guest else { throw Failure.invalid }
    try require(SecCodeCopyStaticCode(guest, [], &code) == errSecSuccess)
    guard let code else { throw Failure.invalid }
    return try hashOfCode(code)
}

struct Identity: Codable, Equatable {
    let release: Version
    let program, signer: String
    let hash: Data
    let inode: UInt64

    static func inspect(_ app: URL, expectedMinimum: String? = nil) throws -> Self {
        let bin = app.appendingPathComponent("Contents/MacOS/prev")
        let plist = app.appendingPathComponent("Contents/Info.plist")
        try require(app.resolvingSymlinksInPath().path == app.path && bin.resolvingSymlinksInPath().path == bin.path)
        guard let info = try PropertyListSerialization.propertyList(from: Data(contentsOf: plist), format: nil) as? [String: Any],
              info["CFBundleIdentifier"] as? String == bundleID, info["CFBundleExecutable"] as? String == "prev",
              info["CoveBuildKind"] as? String == "public",
              let version = info["CFBundleShortVersionString"] as? String,
              let build = info["CFBundleVersion"] as? String,
              let inode = try files.attributesOfItem(atPath: bin.path)[.systemFileNumber] as? UInt64
        else { throw Failure.invalid }
        if let expectedMinimum { try require(info["LSMinimumSystemVersion"] as? String == expectedMinimum) }
        try require(try run("/usr/bin/lipo", ["-archs", bin.path]) == "arm64")
        try run("/usr/bin/codesign", ["--verify", "--strict", "--deep", app.path])
        var code: SecStaticCode?, dictionary: CFDictionary?
        try require(SecStaticCodeCreateWithPath(app as CFURL, [], &code) == errSecSuccess)
        guard let code else { throw Failure.invalid }
        try require(SecCodeCopySigningInformation(code, SecCSFlags(rawValue: kSecCSSigningInformation), &dictionary) == errSecSuccess)
        guard let cert = ((dictionary as? [String: Any])?[kSecCodeInfoCertificates as String] as? [SecCertificate])?.first,
              SecCertificateCopySubjectSummary(cert) as String? == "Cove Release Signing" else { throw Failure.invalid }
        return try Self(release: Version(version: version, build: build),
                        program: Data(contentsOf: bin, options: .mappedIfSafe).digest,
                        signer: (SecCertificateCopyData(cert) as Data).digest, hash: hashOfCode(code), inode: inode)
    }
}

func eligible(_ app: URL, _ stage: URL) -> Bool {
    let parent = app.deletingLastPathComponent()
    guard !app.path.contains("/AppTranslocation/"), !app.path.hasPrefix("/Volumes/"),
          files.isWritableFile(atPath: parent.path), files.isWritableFile(atPath: app.path),
          let a = try? files.attributesOfFileSystem(forPath: app.path)[.systemNumber] as? NSNumber,
          let b = try? files.attributesOfFileSystem(forPath: stage.path)[.systemNumber] as? NSNumber else { return false }
    return a == b
}

func untagged(_ app: URL) throws {
    let attributes = try run("/usr/bin/xattr", ["-r", app.path])
    try require(!attributes.split(whereSeparator: \.isNewline).contains {
        $0.components(separatedBy: ": ").last == "com.apple.quarantine"
    })
}

struct Ticket: Codable {
    let old, new: Identity
    let expires: Int
}

func stageUpdate(app: URL, stage: URL, running: Version, keys: [Data], parent: pid_t,
                 clicked: Bool, enabled: @escaping () -> Bool) throws -> Ticket? {
    guard eligible(app, stage) else { throw Failure.unavailable }
    let old = try Identity.inspect(app)
    try require(try runningHash(parent) == old.hash && old.release == running)
    // A normal Quit installs without relaunching. The next check runs in the new app.
    retireConfirmedStage(root: stage.deletingLastPathComponent(), app: app, running: old)
    return try stageRelease(stage: stage, running: running, old: old, keys: keys, enabled: enabled,
                            archiveName: "Cove.app", inspect: { try Identity.inspect($0, expectedMinimum: $1) }) { address, limit in
        guard let url = URL(string: address) else { throw Failure.invalid }
        return try Transfer(limit, clicked: clicked, enabled: enabled).get(url)
    }
}

func stageRelease(stage: URL, running: Version, old: Identity, keys: [Data], enabled: () -> Bool,
                  archiveName: String, inspect: (URL, String) throws -> Identity,
                  fetch: (String, Int) throws -> Data) throws -> Ticket? {
    guard enabled() else { throw Failure.disabled }
    let data = try fetch(releases + "/latest/download/cove-update.json", 8192)
    let sig = try fetch(releases + "/latest/download/cove-update.json.sig", 64)
    let m = try Manifest.verified(data, sig, keys: keys)
    // The date guards an offer. Without one, an old date is no failure.
    if try m.release == running || m.release.precedes(running) { return nil }
    guard m.expires > Int(Date().timeIntervalSince1970) else { throw Failure.unavailable }
    try m.validate(running: running, installed: old.release, fingerprint: old.signer)
    let blocked = stage.deletingLastPathComponent().appendingPathComponent("blocked-" + m.version)
    guard !files.fileExists(atPath: blocked.path) else { throw Failure.unavailable }
    print("downloading " + m.version)
    fflush(stdout)
    let archive = try fetch(releases + "/download/\(m.tag)/\(m.zip)", m.length)
    try m.checkArchive(archive)
    let zip = stage.appendingPathComponent(m.zip)
    try archive.write(to: zip, options: .withoutOverwriting)
    let unpack = stage.appendingPathComponent("unpacked")
    try run("/usr/bin/ditto", ["-x", "-k", zip.path, unpack.path])
    try files.removeItem(at: zip)
    let candidate = unpack.appendingPathComponent(archiveName)
    try untagged(candidate)
    let next = try inspect(candidate, m.minimum)
    try require(next.release == m.release && next.signer == m.signer && enabled())
    try flushAll(candidate)
    return Ticket(old: old, new: next, expires: m.expires)
}
