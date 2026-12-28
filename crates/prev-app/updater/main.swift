import Foundation

umask(0o077)
let args = CommandLine.arguments
guard args.count == 9, let pid = pid_t(args[4]), pid > 1 else { exit(1) }
let app = URL(fileURLWithPath: args[2]), stage = URL(fileURLWithPath: args[3])
let preference = stage.deletingLastPathComponent().appendingPathComponent("automatic")
func enabled() -> Bool {
    guard files.fileExists(atPath: preference.path) else { return true }
    return (try? Data(contentsOf: preference)) == Data("on".utf8)
}
do {
    switch args[1] {
    case "check":
        let keys = args[7].split(separator: ",").compactMap { Data(base64Encoded: String($0)) }
        try require(keys.count == 2 && keys[0] != keys[1] && keys.allSatisfy { $0.count == 32 })
        if let ticket = try stageUpdate(app: app, stage: stage, running: Version(version: args[5], build: args[6]),
                                        keys: keys, parent: pid, clicked: args[8] == "clicked", enabled: enabled) {
            print("ready \(ticket.new.release.version) \(try JSONEncoder().encode(ticket).base64EncodedString())")
        } else { print("current") }
    case "install":
        guard let bytes = Data(base64Encoded: args[5]) else { throw Failure.invalid }
        let ticket = try JSONDecoder().decode(Ticket.self, from: bytes)
        try install(ticket, app: app, stage: stage, pid: pid, restart: args[6] == "restart", enabled: enabled)
    default: throw Failure.invalid
    }
} catch Failure.offline { print("offline") }
catch Failure.unavailable { print("download") }
catch { print("failed"); exit(1) }
