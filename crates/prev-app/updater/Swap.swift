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
    /// How long another Cove may take to be gone, in seconds.
    var patience = 5.0
    let inspect: (URL) throws -> Identity
    let busy: () -> Bool
    let enabled: () -> Bool
    let start: (URL) -> Void
    let healthy: (Launch) -> Bool

    /// Notes which version starts next. The other one may only open the windows.
    @discardableResult
    func prepare(_ target: Version, save: (Data, URL) throws -> Void = keep) throws -> Launch {
        let launch = Launch(nonce: UUID().uuidString, version: target.version, build: target.build,
                            path: app.path, folder: folder.lastPathComponent, restart: restart,
                            fallback: target == ticket.new.release ? ticket.old.release : ticket.new.release)
        try save(JSONEncoder().encode(launch), folder.deletingLastPathComponent().appendingPathComponent("launch.json"))
        return launch
    }

    /// macOS can list Cove for a moment after its process is gone.
    private func gone() -> Bool {
        let until = ProcessInfo.processInfo.systemUptime + patience
        while busy() {
            guard ProcessInfo.processInfo.systemUptime < until else { return false }
            Thread.sleep(forTimeInterval: 0.1)
        }
        return true
    }

    /// The Mac may go off between any two steps. What lies on the disk then is
    /// in the tests, step for step.
    func perform(swap: (URL, URL) throws -> Void = exchange, save: (Data, URL) throws -> Void = keep) throws {
        let root = folder.deletingLastPathComponent()
        var exchanged = false
        func exchangeAndStart() throws {
            try require(enabled() && gone())
            try require(try inspect(app) == ticket.old && inspect(candidate) == ticket.new)
            try require(try ticket.old.release.precedes(ticket.new.release))
            try require(ticket.old.signer == ticket.new.signer && ticket.expires > Int(Date().timeIntervalSince1970))
            try untagged(candidate)
            try save(JSONEncoder().encode(ticket), folder.appendingPathComponent("recovery.json"))
            let launch = try prepare(ticket.new.release, save: save)
            try require(enabled() && gone())
            try swap(app, candidate)
            exchanged = true
            guard restart else { return }
            let session = folder.appendingPathComponent("relaunch.toml")
            let pending = try? Data(contentsOf: session)
            start(app)
            guard !healthy(launch) else { return }
            // A slow, still-running app must never be swapped out from under its process.
            try require(try inspect(app) == ticket.new && inspect(candidate) == ticket.old && !busy())
            try save(Data(), root.appendingPathComponent("blocked-" + ticket.new.release.version))
            if let pending, !files.fileExists(atPath: session.path) {
                try save(pending, session)
            }
            try prepare(ticket.old.release, save: save)
            try swap(app, candidate)
            start(app)
        }
        try locked(lock) {
            do {
                try exchangeAndStart()
            } catch {
                // Keep the install lock until the original app has been checked
                // and reopened. A concurrent installer must wait for both.
                if restart, !exchanged, gone(), (try? inspect(app)) == ticket.old {
                    _ = try? prepare(ticket.old.release, save: save)
                    start(app)
                }
                throw error
            }
        }
    }
}

// Only retire the recorded exchange after the replacement has proved it launched.
// Leave failed swaps, outstanding session restores and unrelated stages alone.
func retireConfirmedStage(root: URL, app: URL, running: Identity) {
    let record = root.appendingPathComponent("launch.json")
    guard root.path == files.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/prev/Updates").path,
          let data = try? Data(contentsOf: record),
          let launch = try? JSONDecoder().decode(Launch.self, from: data),
          launch.path == app.path, launch.version == running.release.version, launch.build == running.release.build,
          launch.folder.hasPrefix("stage-"), !launch.folder.contains("/"), UUID(uuidString: launch.nonce) != nil
    else { return }
    let stage = root.appendingPathComponent(launch.folder)
    let journal = stage.appendingPathComponent("recovery.json")
    let backup = stage.appendingPathComponent("unpacked/Cove.app")
    // Cove takes the first name off the list of windows once it has started to open them.
    let lists = ["relaunch.toml", "relaunch-tried.toml"]
    guard !lists.contains(where: { files.fileExists(atPath: stage.appendingPathComponent($0).path) }),
          let previous = try? Identity.inspect(backup), previous.release == launch.fallback,
          previous.signer == running.signer, (try? previous.release.precedes(running.release)) == true,
          confirmed(launch, at: stage, hash: running.hash, alive: { (try? runningHash($0)) == $1 }, seconds: 0, grace: 0)
    else { return }
    // Only this exact successful exchange can finish its recovery journal.
    if let bytes = try? Data(contentsOf: journal),
       let ticket = try? JSONDecoder().decode(Ticket.self, from: bytes),
       ticket.new == running, ticket.old == previous {
        try? files.removeItem(at: journal)
    }
    guard let names = try? files.contentsOfDirectory(atPath: stage.path),
          !names.contains("recovery.json"), !lists.contains(where: names.contains) else { return }
    try? files.removeItem(at: stage)
}

func install(_ ticket: Ticket, app: URL, stage: URL, pid: pid_t, restart: Bool, enabled: @escaping () -> Bool) throws {
    let lock = app.deletingLastPathComponent().appendingPathComponent(".Cove-install.lock")
    let candidate = stage.appendingPathComponent("unpacked/Cove.app")
    let swap = Swap(app: app, candidate: candidate, folder: stage, lock: lock, ticket: ticket, restart: restart,
        inspect: { try Identity.inspect($0) },
        busy: {
            // The list of apps only changes while this runs, and can still name one that has ended.
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            return NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).contains {
                !$0.isTerminated && $0.processIdentifier > 0 && (kill($0.processIdentifier, 0) == 0 || errno == EPERM)
            }
        },
        enabled: enabled, start: { _ = try? run("/usr/bin/open", ["-n", $0.path]) },
        healthy: { confirmed($0, at: stage, hash: ticket.new.hash, alive: { (try? runningHash($0)) == $1 }) })
    // Cove has left its windows with this update alone. If the Mac goes off now, or
    // nothing comes of it, the next start still finds them.
    if restart { _ = try? swap.prepare(ticket.old.release) }
    // Nobody but this brings Cove back after a restart, so it waits longer for it to end.
    let deadline = ProcessInfo.processInfo.systemUptime + (restart ? 600 : 60)
    while kill(pid, 0) == 0 || (errno != ESRCH && errno != EPERM) {
        try require(ProcessInfo.processInfo.systemUptime < deadline)
        Thread.sleep(forTimeInterval: 0.1)
    }
    do {
        try swap.perform()
        if restart, (try? Identity.inspect(app)) == ticket.new {
            retireConfirmedStage(root: stage.deletingLastPathComponent(), app: app, running: ticket.new)
        }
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
