import AppKit
import Foundation

func locked<T>(_ lock: URL, _ body: () throws -> T) throws -> T {
    let fd = open(lock.path, O_CREAT | O_RDWR | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard fd >= 0 else { throw Failure.invalid }
    defer { close(fd) }
    try require(lockf(fd, F_LOCK, 0) == 0)
    return try body()
}

struct Launch: Codable {
    let nonce, version, build, path, folder: String
    let restart: Bool
    let fallback: Version
}

struct Confirmation: Codable {
    let nonce, version, build: String
    let pid: pid_t
}

func confirmed(_ launch: Launch, at folder: URL, hash: Data,
               alive: (pid_t, Data) -> Bool, seconds: Double = 10, grace: Double = 3) -> Bool {
    let until = ProcessInfo.processInfo.systemUptime + seconds
    let path = folder.appendingPathComponent("launch-ok-" + launch.nonce)
    repeat {
        if let data = try? Data(contentsOf: path),
           let proof = try? JSONDecoder().decode(Confirmation.self, from: data),
           proof.nonce == launch.nonce, proof.version == launch.version, proof.build == launch.build, proof.pid > 1 {
            Thread.sleep(forTimeInterval: grace)
            return alive(proof.pid, hash) || files.fileExists(atPath: folder.appendingPathComponent("clean-" + launch.nonce).path)
        }
        Thread.sleep(forTimeInterval: 0.1)
    } while ProcessInfo.processInfo.systemUptime < until
    return false
}

func exchange(_ first: URL, _ second: URL) throws {
    try require(renamex_np(first.path, second.path, UInt32(RENAME_SWAP)) == 0)
}

struct Swap {
    let app, candidate, folder, lock: URL
    let ticket: Ticket
    let restart: Bool
    let inspect: (URL) throws -> Identity
    let busy: () -> Bool
    let enabled: () -> Bool
    let start: (URL) -> Void
    let healthy: (Launch) -> Bool

    func perform(swap: (URL, URL) throws -> Void = exchange) throws {
        let root = folder.deletingLastPathComponent()
        let record = root.appendingPathComponent("launch.json")
        func prepare(_ target: Version) throws -> Launch {
            let launch = Launch(nonce: UUID().uuidString, version: target.version, build: target.build,
                                path: app.path, folder: folder.lastPathComponent, restart: restart,
                                fallback: target == ticket.new.release ? ticket.old.release : ticket.new.release)
            try JSONEncoder().encode(launch).write(to: record, options: .atomic)
            return launch
        }
        try locked(lock) {
            try require(enabled() && !busy())
            try require(try inspect(app) == ticket.old && inspect(candidate) == ticket.new)
            try require(try ticket.old.release.precedes(ticket.new.release))
            try require(ticket.old.signer == ticket.new.signer && ticket.expires > Int(Date().timeIntervalSince1970))
            try untagged(candidate)
            try JSONEncoder().encode(ticket).write(to: folder.appendingPathComponent("recovery.json"), options: .atomic)
            let launch = try prepare(ticket.new.release)
            do {
                try require(enabled() && !busy())
                try swap(app, candidate)
            } catch {
                if restart { _ = try prepare(ticket.old.release); start(app) }
                throw error
            }
            guard restart else { return }
            let session = folder.appendingPathComponent("relaunch.toml")
            let pending = try? Data(contentsOf: session)
            start(app)
            guard !healthy(launch) else { return }
            // A slow, still-running app must never be swapped out from under its process.
            try require(try inspect(app) == ticket.new && inspect(candidate) == ticket.old && !busy())
            try Data().write(to: root.appendingPathComponent("blocked-" + ticket.new.release.version), options: .atomic)
            if let pending, !files.fileExists(atPath: session.path) {
                try pending.write(to: session, options: .withoutOverwriting)
            }
            _ = try prepare(ticket.old.release)
            try swap(app, candidate)
            start(app)
        }
    }
}

func install(_ ticket: Ticket, app: URL, stage: URL, pid: pid_t, restart: Bool, enabled: @escaping () -> Bool) throws {
    let lock = app.deletingLastPathComponent().appendingPathComponent(".Cove-install.lock")
    let candidate = stage.appendingPathComponent("unpacked/Cove.app")
    let deadline = ProcessInfo.processInfo.systemUptime + 60
    while kill(pid, 0) == 0 || errno != ESRCH {
        try require(ProcessInfo.processInfo.systemUptime < deadline)
        Thread.sleep(forTimeInterval: 0.1)
    }
    let swap = Swap(app: app, candidate: candidate, folder: stage, lock: lock, ticket: ticket, restart: restart,
        inspect: { try Identity.inspect($0) },
        busy: { NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).contains { !$0.isTerminated } },
        enabled: enabled, start: { _ = try? run("/usr/bin/open", ["-n", $0.path]) },
        healthy: { confirmed($0, at: stage, hash: ticket.new.hash, alive: { (try? runningHash($0)) == $1 }) })
    do {
        try swap.perform()
    } catch {
        // Only discard the verified download before an exchange. A recovery
        // record means this folder could now contain the user's previous app.
        let expectedRoot = files.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/prev/Updates")
        if stage.deletingLastPathComponent().path == expectedRoot.path,
           stage.lastPathComponent.hasPrefix("stage-"),
           !files.fileExists(atPath:stage.appendingPathComponent("recovery.json").path),
           (try? Identity.inspect(candidate)) == ticket.new {
            try? files.removeItem(at: candidate)
        }
        throw error
    }
}
