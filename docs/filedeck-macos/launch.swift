import AppKit

// Use Launch Services, as Finder does, with a fresh process and a scratch HOME.
let args = CommandLine.arguments
let app = URL(fileURLWithPath: args[1])
let config = NSWorkspace.OpenConfiguration()
config.createsNewApplicationInstance = true
config.activates = true
config.environment = ["HOME": args[2], "FD_CASE": args[3], "FD_N": args[4]]
let started = UInt64(Date().timeIntervalSince1970 * 1e9)
NSWorkspace.shared.openApplication(at: app, configuration: config) { running, error in
    guard let running = running, running.bundleURL?.resolvingSymlinksInPath().path == app.resolvingSymlinksInPath().path else {
        print("Unexpected launch result", running as Any, error as Any)
        exit(1)
    }
    print(running.processIdentifier, started)
    exit(0)
}
RunLoop.main.run()
