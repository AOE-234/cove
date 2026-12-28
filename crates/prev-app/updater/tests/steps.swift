import Foundation

// What lies on the disk if the Mac goes off between any two steps of an update.
// Each step runs in a program of its own, which ends right there.

struct Trial {
    let root: URL
    static let old = Version(version: "1.0.0", build: "1.0"), new = Version(version: "1.1.0", build: "1.1")
    static let parts = ["Contents/MacOS/prev", "Contents/Resources/words"]
    var app: URL { root.appendingPathComponent("TrialReader.app") }
    var stage: URL { root.appendingPathComponent("stage-trial") }
    var candidate: URL { stage.appendingPathComponent("unpacked/TrialUpdate.app") }
    var waiting: URL { stage.appendingPathComponent("relaunch.toml") }
    var tried: URL { stage.appendingPathComponent("relaunch-tried.toml") }
    var record: URL { root.appendingPathComponent("launch.json") }

    func make(windows: Bool) throws {
        for (bundle, words) in [(app, "old"), (candidate, "new")] {
            for part in Self.parts {
                let file = bundle.appendingPathComponent(part)
                try files.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
                try Data(words.utf8).write(to: file)
            }
        }
        if windows { try Data("windows".utf8).write(to: waiting) }
    }

    /// Only an app with all of its parts from one version counts.
    func inspect(_ bundle: URL) throws -> Identity {
        let words = try Self.parts.map { try Data(contentsOf: bundle.appendingPathComponent($0)) }
        try require(words[0] == words[1] && [Data("old".utf8), Data("new".utf8)].contains(words[0]))
        return Identity(release: words[0] == Data("old".utf8) ? Self.old : Self.new, program: words[0].digest,
                        signer: "fixture", hash: words[0], inode: 1)
    }

    func swap(restart: Bool, pass: @escaping (String) -> Void, healthy: Bool) throws -> Swap {
        let ticket = try Ticket(old: inspect(app), new: inspect(candidate), expires: Int(Date().timeIntervalSince1970) + 300)
        return Swap(app: app, candidate: candidate, folder: stage, lock: root.appendingPathComponent(".Cove-install.lock"),
                    ticket: ticket, restart: restart, patience: 0,
                    inspect: { pass("look at " + $0.lastPathComponent); return try inspect($0) },
                    busy: { pass("ask for a running Cove"); return false },
                    enabled: { pass("ask for the switch"); return true },
                    start: { _ in
                        // As Cove does when it starts to open its windows.
                        if files.fileExists(atPath: waiting.path) { _ = rename(waiting.path, tried.path) }
                        pass("start Cove")
                    },
                    healthy: { _ in pass("wait for Cove"); return healthy })
    }
}

/// An update that ends at a step: `works`, `fails` (and goes back) or `quit`.
func update(_ root: URL, as kind: String, until last: Int) throws {
    var step = 0
    func pass(_ name: String) {
        step += 1
        guard step == last else { return }
        print(name)
        fflush(stdout)
        _exit(3)
    }
    func save(_ data: Data, _ url: URL) throws {
        pass("write " + url.lastPathComponent)
        try keep(data, at: url)
        pass("wrote " + url.lastPathComponent)
    }
    let swap = try Trial(root: root).swap(restart: kind != "quit", pass: pass, healthy: kind == "works")
    if kind != "quit" { try swap.prepare(Trial.old, save: save) }
    try swap.perform(swap: { first, second in
        pass("exchange the apps")
        try exchange(first, second)
        pass("exchanged the apps")
    }, save: save)
}

func everyStep() throws {
    guard let program = Bundle.main.executableURL else { fail("where is this program?") }
    for kind in ["works", "fails", "quit"] {
        var step = 0, ended = false
        while !ended {
            step += 1
            let root = files.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent(UUID().uuidString)
            try files.createDirectory(at: root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
            defer { try? files.removeItem(at: root) }
            let trial = Trial(root: root)
            try trial.make(windows: kind != "quit")

            let process = Process(), pipe = Pipe()
            process.executableURL = program
            process.arguments = ["step", root.path, String(step), kind]
            process.standardOutput = pipe
            try process.run()
            let said = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            process.waitUntilExit()
            guard [0, 3].contains(process.terminationStatus) else { fail("\(kind) \(step) ended by itself") }
            ended = process.terminationStatus == 0
            let name = ended ? "the end" : said.trimmingCharacters(in: .whitespacesAndNewlines)
            func hold(_ test: Bool, _ label: String) { if !test { fail("\(kind), \(step), \(name): \(label)") } }

            guard let here = try? trial.inspect(trial.app).release, let beside = try? trial.inspect(trial.candidate).release
            else { fail("\(kind), \(step), \(name): an app is not whole") }
            hold(here != beside, "both versions are there, one in its place")
            if beside == Trial.old {
                let journal = try? JSONDecoder().decode(Ticket.self, from: Data(contentsOf: trial.stage.appendingPathComponent("recovery.json")))
                hold(journal?.old.release == Trial.old, "the app from before is marked, so nothing clears it away")
            }
            let written = files.fileExists(atPath: trial.record.path)
            let launch = try? JSONDecoder().decode(Launch.self, from: Data(contentsOf: trial.record))
            hold(!written || launch != nil, "the note for the next start is whole")
            var windows = "no windows were left"
            if kind != "quit" {
                hold(written || step == 1, "the next start has a note")
                let list = [trial.waiting, trial.tried].first { files.fileExists(atPath: $0.path) }
                hold(list.flatMap { try? Data(contentsOf: $0) } == Data("windows".utf8), "the list of windows is whole")
                if let launch {
                    let release = Version(version: launch.version, build: launch.build)
                    hold([release, launch.fallback].contains(here) && launch.path == trial.app.path
                         && launch.folder == trial.stage.lastPathComponent && launch.restart, "the next start may open the windows")
                }
                windows = !written ? "windows not found" : list == trial.waiting ? "windows open again" : "windows were tried"
            }
            print("\(kind) \(step), \(name): \(here.version) in place, \(windows)")

            if here == Trial.old {
                try trial.swap(restart: false, pass: { _ in }, healthy: true).perform()
                hold((try? trial.inspect(trial.app).release) == Trial.new, "a later update still goes in")
            }
        }
        check(step > 10, "\(kind): whole apps and a way on after each of \(step - 1) steps")
    }
}
