// #EXP-2827: the stand-in app's executable for the epoch proof (a throwaway
// hosted Mac only). It reports what macOS lets THIS process do, then exits;
// with STANDIN_LOOP=<file> it keeps running and appends a reading every
// second (a copy that was running before a grant changed).
import ApplicationServices
import CoreGraphics
import Foundation

func reading() -> String {
    "accessibility=\(AXIsProcessTrusted()) screen=\(CGPreflightScreenCaptureAccess())\n"
}
let env = ProcessInfo.processInfo.environment
if let loop = env["STANDIN_LOOP"] {
    FileManager.default.createFile(atPath: loop, contents: nil)
    let handle = FileHandle(forWritingAtPath: loop)
    for _ in 0..<600 {
        handle?.seekToEndOfFile()
        handle?.write(reading().data(using: .utf8)!)
        Thread.sleep(forTimeInterval: 1)
    }
    exit(0)
}
let line = reading()
if let path = env["STANDIN_OUT"] {
    try? line.write(toFile: path, atomically: true, encoding: .utf8)
}
print(line, terminator: "")
