// #EXP-2827: the stand-in app's executable for the epoch proof
// (`tcc-epoch-proof.yml`, a throwaway hosted Mac only). It reports what macOS
// lets THIS bundle do, then exits.
import ApplicationServices
import CoreGraphics
import Foundation

let line = "accessibility=\(AXIsProcessTrusted()) screen=\(CGPreflightScreenCaptureAccess())\n"
if let path = ProcessInfo.processInfo.environment["STANDIN_OUT"] {
    try? line.write(toFile: path, atomically: true, encoding: .utf8)
}
print(line, terminator: "")
