import CryptoKit
import Foundation

func fail(_ label: String) -> Never {
    FileHandle.standardError.write(Data("FAIL \(label)\n".utf8))
    exit(1)
}

func rejects(_ block: () throws -> Void) {
    do { try block() } catch { return }
    fail("accepted invalid input")
}

func check(_ test: Bool, _ label: String) {
    if !test { fail(label) }
    print("PASS " + label)
}

/// `try!` and an error at the top level would crash instead of failing.
func must<T>(_ block: () throws -> T) -> T {
    do { return try block() } catch { fail("\(error)") }
}

func fails(as expected: Failure, _ block: () throws -> Void) -> Bool {
    do { try block() } catch { return error as? Failure == expected }
    return false
}

func trial() throws {
let root = files.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent(UUID().uuidString)
try files.createDirectory(at: root, withIntermediateDirectories: false, attributes: [.posixPermissions:0o700])
defer { try? files.removeItem(at: root) }
let key = Curve25519.Signing.PrivateKey(), spare = Curve25519.Signing.PrivateKey()
let keys = [key.publicKey.rawRepresentation, spare.publicKey.rawRepresentation]
let before = Version(version:"0.14.23",build:"14.23")
let after = Version(version:"0.14.24",build:"14.24")
let app = root.appendingPathComponent("TrialReader.app")
let source = root.appendingPathComponent("TrialUpdate.app")
let stage = root.appendingPathComponent("stage-trial")
let next = stage.appendingPathComponent("unpacked/TrialUpdate.app")
let lock = root.appendingPathComponent(".Cove-install.lock")
let expiry = Int(Date().timeIntervalSince1970)+300
let bin = "Contents/MacOS/prev"
for path in [app, source] {
    try files.createDirectory(at: path.appendingPathComponent("Contents/MacOS"), withIntermediateDirectories:true)
    try Data((path == app ? "old" : "new").utf8).write(to: path.appendingPathComponent(bin))
}
try files.createDirectory(at:stage,withIntermediateDirectories:false)

func inspect(_ url:URL) throws -> Identity {
    let file = url.appendingPathComponent(bin)
    let data = try Data(contentsOf:file)
    guard let inode = try files.attributesOfItem(atPath:file.path)[.systemFileNumber] as? UInt64 else { throw Failure.invalid }
    return Identity(release:data == Data("old".utf8) ? before : after,program:data.digest,signer:"fixture",hash:data,inode:inode)
}
check(eligible(app,stage) && !eligible(URL(fileURLWithPath:"/Volumes/ReadOnly/TrialReader.app"),stage),
      "same volume and disk image fallback")
let translocated = root.appendingPathComponent("AppTranslocation/TrialReader.app")
try files.createDirectory(at:translocated,withIntermediateDirectories:true)
check(!eligible(translocated,stage),"translocation fallback")
let old = try inspect(app)
let archive = root.appendingPathComponent("trial.zip")
try run("/usr/bin/ditto",["-c","-k","--keepParent",source.path,archive.path])
let zip = try Data(contentsOf:archive)
let valid:[String:Any] = ["version":after.version,"build":after.build,"minimum":"26.0","arch":"arm64","tag":"v0.14.24",
 "bundle":bundleID,"signer":"fixture","zip":"Cove-0.14.24-arm64.zip","channel":"stable","length":zip.count,"sha256":zip.digest,"expires":expiry]
let body = try JSONSerialization.data(withJSONObject:valid)
let sig = try key.signature(for:body)
let m = try Manifest.verified(body,sig,keys:keys)
try m.validate(running:before,installed:before,fingerprint:"fixture")
_ = try Manifest.verified(body,spare.signature(for:body),keys:keys)
rejects { _ = try Manifest.verified(body,sig,keys:[keys[1]]) }
var corrupt = zip
corrupt[1] ^= 1
var forged = valid
forged["sha256"] = corrupt.digest
rejects { _ = try Manifest.verified(JSONSerialization.data(withJSONObject:forged),sig,keys:keys) }
rejects { try m.checkArchive(corrupt) }
rejects { try m.checkArchive(zip.dropLast()) }
rejects { try m.validate(running:after,installed:before,fingerprint:"fixture") }
rejects { try m.validate(running:before,installed:Version(version:"0.14.25",build:"14.25"),fingerprint:"fixture") }
for (name,bad) in ["arch":"x86_64","channel":"nightly","build":"14.20","bundle":"another","tag":"v1","signer":"other",
                  "minimum":"999.0","expires":0,"zip":"../trial.zip"] as [String:Any] {
    var fields = valid
    fields[name] = bad
    let data = try JSONSerialization.data(withJSONObject:fields)
    let badManifest = try Manifest.verified(data,key.signature(for:data),keys:keys)
    rejects { try badManifest.validate(running:before,installed:before,fingerprint:"fixture") }
}
check(!files.fileExists(atPath:next.path),"signature, spare, recomputed checksum, truncation, versions, expiry, identity and channel")
check(!allowed(URL(string:"https://github.com.example.org/path")!) && !allowed(URL(string:"http://github.com")!) &&
      allowed(URL(string:"https://release-assets.githubusercontent.com/file")!), "redirect policy")
guard CommandLine.arguments.count == 3 else { fail("missing trial server or folder") }
let server = CommandLine.arguments[1]
guard server.hasPrefix("http://127.0.0.1:") else { fail("the trial server is not on this Mac") }
for (name,data) in [("manifest",body),("signature",sig),("archive",zip)] {
    try data.write(to:URL(fileURLWithPath:CommandLine.arguments[2]).appendingPathComponent(name))
}
var calls = 0
func prepare(_ enabled: Bool) throws -> Ticket? {
    try stageRelease(stage:stage,running:before,old:old,keys:keys,enabled:{enabled},archiveName:"TrialUpdate.app",
                     inspect:{ url, minimum in try require(minimum=="26.0"); return try inspect(url) }) { address, limit in
        calls += 1
        let file = address.hasSuffix(".sig") ? "signature" : address.hasSuffix(".zip") ? "archive" : "manifest"
        guard let url = URL(string:server+"/"+file) else { fail("invalid trial address") }
        return try Transfer(limit,clicked:false,enabled:{enabled}).fetch(url)
    }
}
rejects { _ = try prepare(false) }
check(calls==0,"off makes zero requests")
guard try prepare(true) != nil else { fail("no update was offered") }
check(try calls==3 && inspect(next).program == Data("new".utf8).digest,"loopback signed update staged with ditto")
let innocent = next.appendingPathComponent("com.apple.quarantine.txt")
try Data().write(to: innocent)
try run("/usr/bin/xattr", ["-w", "com.example.note", "sample", innocent.path])
let benign = (try? untagged(next)) != nil
try files.removeItem(at: innocent)
try run("/usr/bin/xattr",["-w","com.apple.quarantine","0081;00000000;Trial;",next.path])
rejects { try untagged(next) }
// Preserve the tagged fixture. Install a separate clean extraction for the remaining cases.
try files.moveItem(at:next,to:root.appendingPathComponent("TaggedTrial.app"))
try run("/usr/bin/ditto",["-x","-k",archive.path,next.deletingLastPathComponent().path])
let cleanTicket = Ticket(old:old,new:try inspect(next),expires:expiry)
func offer(_ version:Version,expires:Int) throws -> Ticket? {
    var fields = valid
    fields["version"] = version.version
    fields["build"] = version.build
    fields["expires"] = expires
    let data = try JSONSerialization.data(withJSONObject:fields), signature = try key.signature(for:data)
    return try stageRelease(stage:stage,running:before,old:old,keys:keys,enabled:{true},archiveName:"TrialUpdate.app",
                            inspect:{ _,_ in fail("nothing to look at") }) { address, _ in
        if address.hasSuffix(".zip") { fail("fetched an app it cannot use") }
        return address.hasSuffix(".sig") ? signature : data
    }
}
check(try offer(before,expires:1)==nil && offer(Version(version:"0.14.22",build:"14.22"),expires:1)==nil,
      "the running version is up to date, however old its release is")
check(fails(as:.unavailable) { _ = try offer(after,expires:1) },"a newer version with an old date is left to a download by hand")
let daily = Transfer.settings(clicked:false), clicked = Transfer.settings(clicked:true)
check(!daily.allowsExpensiveNetworkAccess && !daily.allowsConstrainedNetworkAccess &&
      clicked.allowsExpensiveNetworkAccess && clicked.allowsConstrainedNetworkAccess,
      "only a check somebody asked for uses a phone's connection")
for settings in [daily,clicked] {
    check(settings.httpCookieStorage==nil && settings.urlCredentialStorage==nil && settings.urlCache==nil,"no cookies, passwords or cache")
}
check(try flushAll(next)==4,"each folder and file of the new app waits for the disk")
rejects { try flushAll(root.appendingPathComponent("Missing.app")) }
var relaunch = true, launches:[String]=[], busy = false, enabled = true
var asked = 0, late = 0
var health: (Launch) -> Bool = { _ in false }
func transaction(_ ticket: Ticket = cleanTicket) -> Swap {
    Swap(app:app,candidate:next,folder:stage,lock:lock,ticket:ticket,restart:relaunch,
         patience:0.35,inspect:inspect,busy:{ asked += 1; return busy || asked <= late },enabled:{enabled},start:{ app in launches.append(must { try inspect(app).program }) },
         healthy:{health($0)})
}
let first=old.program, second=cleanTicket.new.program
let expired = Ticket(old:old,new:cleanTicket.new,expires:1)
rejects { try transaction(expired).perform() }
check(try inspect(app)==old && launches==[first],"an expired offer starts the same app again")
let again = try JSONDecoder().decode(Launch.self,from:Data(contentsOf:root.appendingPathComponent("launch.json")))
check(again.version==before.version && again.restart && again.folder==stage.lastPathComponent,"with its windows")
launches=[]
relaunch=false
rejects { try transaction(expired).perform() }
check(launches.isEmpty,"an expired offer at an ordinary Quit starts nothing")
relaunch=true
let journal = stage.appendingPathComponent("recovery.json")
try files.createDirectory(at:journal,withIntermediateDirectories:false)
rejects {try transaction().perform()}
check(try inspect(app)==old && launches==[first],"unwritable journal prevents exchange")
try files.removeItem(at:journal)
launches=[]
enabled=false
rejects { try transaction().perform() }
enabled=true
check(try inspect(app)==old && launches==[first],"off vetoes exchange")
launches=[]
busy=true
rejects { try transaction().perform() }
busy=false
check(try launches.isEmpty && inspect(app)==old,"running vetoes exchange, and is not started twice")
health = { _ in true }
asked=0
late=2
try transaction().perform()
late=0
check(try inspect(app)==cleanTicket.new && launches==[second],"an app that macOS lists a moment too long is waited for")
try exchange(app,next)
launches=[]
health = { _ in false }
rejects { try transaction().perform(swap:{ _,_ in throw CocoaError(.fileWriteOutOfSpace) }) }
check(try inspect(app)==old && launches==[first],"swap failure leaves old app intact and starts it")
launches=[]
let record = root.appendingPathComponent("launch.json")
rejects { try transaction().perform(swap:{ _,_ in
    try files.removeItem(at:record)
    try files.createDirectory(at:record,withIntermediateDirectories:false)
    throw CocoaError(.fileWriteOutOfSpace)
}) }
try files.removeItem(at:record)
let restarted = launches == [first]
launches=[]
check(benign, "a file name cannot quarantine a clean bundle")
check(restarted, "failed exchange relaunches even if the launch record cannot be written")
health = { launch in
    confirmed(launch,at:stage,hash:Data(),alive:{_,_ in true},seconds:0,grace:0)
}
try transaction().perform()
check(try inspect(app)==old && launches==[second,first],"open returned but no proof, rollback")
launches=[]
func prove(_ launch:Launch, nonce:String) {
    let proof = Confirmation(nonce:nonce,version:after.version,build:after.build,pid:getpid())
    must { try JSONEncoder().encode(proof).write(to:stage.appendingPathComponent("launch-ok-"+launch.nonce)) }
}
health = { launch in
    prove(launch,nonce:"wrong")
    return confirmed(launch,at:stage,hash:Data(),alive:{_,_ in true},seconds:0,grace:0)
}
try transaction().perform()
check(try launches==[second,first] && inspect(app)==old && files.fileExists(atPath:root.appendingPathComponent("blocked-"+after.version).path),
      "wrong nonce never confirms, rollback and block")
launches=[]
let layout=stage.appendingPathComponent("relaunch.toml")
try Data("windows".utf8).write(to:layout)
health = { launch in
    must { try files.removeItem(at:layout) }
    prove(launch,nonce:launch.nonce)
    return confirmed(launch,at:stage,hash:Data(),alive:{_,_ in false},seconds:0,grace:0)
}
try transaction().perform()
check(try inspect(app)==old && launches==[second,first],"early exit rolls back")
check(try Data(contentsOf:layout)==Data("windows".utf8),"rollback preserves the one-time restore")
launches=[]
health = { launch in
    prove(launch,nonce:launch.nonce)
    return confirmed(launch,at:stage,hash:Data(),alive:{pid,_ in pid==getpid()},seconds:0,grace:0)
}
try transaction().perform()
check(try inspect(app)==cleanTicket.new && inspect(next)==old && launches==[second],"confirmed exchange retains recovery copy")
try exchange(app,next)
launches=[]
relaunch=false
try transaction().perform()
check(try inspect(app)==cleanTicket.new && launches.isEmpty,"ordinary Quit does not relaunch")
try exchange(app,next)
relaunch=true
let local = Data("local".utf8)
func change(_ url:URL,_ bytes:Data) throws {
    let handle = try FileHandle(forWritingTo:url.appendingPathComponent(bin))
    try handle.truncate(atOffset:0); try handle.write(contentsOf:bytes);try handle.close()
}
try change(next,local)
rejects {try transaction().perform()}
try change(next,Data("new".utf8))
check(try inspect(app)==old && launches==[first],"staged tampering")
launches=[]
let fakePlist:[String:String] = ["CFBundleIdentifier":bundleID,"CFBundleExecutable":"prev","CoveBuildKind":"local",
    "CFBundleShortVersionString":before.version,"CFBundleVersion":before.build]
try PropertyListSerialization.data(fromPropertyList:fakePlist,format:.xml,options:0).write(to:app.appendingPathComponent("Contents/Info.plist"))
rejects { _ = try Identity.inspect(app) }
func localInstall() throws -> Process {
    let p = Process()
    p.executableURL = URL(fileURLWithPath:"/bin/zsh")
    p.arguments=["-c", "zmodload zsh/system; zsystem flock -t 5 -f fd \"$1\" || exit 1; print -rn local > \"$2\"","trial",lock.path,app.appendingPathComponent(bin).path]
    try p.run()
    return p
}
let prior = try localInstall()
prior.waitUntilExit()
rejects {try transaction().perform()}
check(try inspect(app).program==local.digest && launches.isEmpty,"local install first wins")
try change(app,Data("old".utf8))
var later:Process?
health = { _ in
    let installer = must { try localInstall() }
    later = installer
    Thread.sleep(forTimeInterval:0.15)
    check(must { try installer.isRunning && inspect(app)==cleanTicket.new },"installer waits on shared lock")
    return false
}
try transaction().perform()
guard let installer = later else { fail("installer did not run") }
installer.waitUntilExit()
check(try inspect(app).program==local.digest && installer.terminationStatus==0,"local install after rollback wins")
try change(app,Data("old".utf8))
health = { _ in must { try change(app,local) }; return false }
rejects {try transaction().perform()}
check(try inspect(app).program==local.digest && inspect(next)==old,"changed target vetoes rollback")
check(try !runningHash(getpid()).isEmpty,"read running code identity")
}

if CommandLine.arguments.count == 5, CommandLine.arguments[1] == "step", let step = Int(CommandLine.arguments[3]) {
    must { try update(URL(fileURLWithPath: CommandLine.arguments[2]), as: CommandLine.arguments[4], until: step) }
    exit(0)
}
must { try trial() }
must { try everyStep() }
