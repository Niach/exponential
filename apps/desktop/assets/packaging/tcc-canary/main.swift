// #EXP-2827: the permission canary, nested in Exponential.app as
// Contents/Helpers/ExpTccCanary.app: the app's own bundle id and signature,
// but NO permission epoch, so it meets only the requirement older releases
// were signed with. The app copies it out of its bundle into a private
// folder and starts it with its responsibility disclaimed; if macOS grants
// IT Screen Recording or Accessibility, the stored grant still accepts older
// builds and the app resets and asks again.
//
// It reads two booleans and nothing else: no capture, no Accessibility call,
// no argument or environment changes what it does. It prints the reading
// and, when its copy's folder holds the app's socket (`answer.sock`, next to
// ExpTccCanary.app), connects to it AS ITSELF and sends the same line: the
// app takes the reading only from a connection whose sender is this exact
// code (its audit token, checked against this binary's code hash).
import ApplicationServices
import CoreGraphics
import Foundation

alarm(10)
let line = "accessibility=\(AXIsProcessTrusted()) screen=\(CGPreflightScreenCaptureAccess())\n"
print(line, terminator: "")
fflush(stdout)

let socketPath = Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("answer.sock").path
let fd = socket(AF_UNIX, SOCK_STREAM, 0)
if fd >= 0 {
    var address = sockaddr_un()
    address.sun_family = sa_family_t(AF_UNIX)
    let fits = socketPath.utf8.count < MemoryLayout.size(ofValue: address.sun_path)
    if fits {
        withUnsafeMutablePointer(to: &address.sun_path) { pointer in
            pointer.withMemoryRebound(to: CChar.self, capacity: MemoryLayout.size(ofValue: address.sun_path)) { strncpy($0, socketPath, MemoryLayout.size(ofValue: address.sun_path) - 1) }
        }
        let connected = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        if connected == 0 {
            _ = line.withCString { write(fd, $0, strlen($0)) }
        }
    }
    close(fd)
}
