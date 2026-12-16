// #EXP-2827: the permission canary, nested in Exponential.app as
// Contents/Helpers/ExpTccCanary.app: the app's own bundle id and signature,
// but NO permission epoch, so it meets only the requirement older releases
// were signed with. The app copies it out of its bundle and starts it with
// its responsibility disclaimed; if macOS grants IT Screen Recording or
// Accessibility, the stored grant still accepts older builds and the app
// resets and asks again.
//
// It reads two booleans and nothing else: no capture, no Accessibility call,
// no argument or environment changes what it does. It prints the reading,
// then waits until its stdin closes (so the app can check the RUNNING
// process's signature), and exits after 10 s at the latest.
import ApplicationServices
import CoreGraphics
import Foundation

alarm(10)
print("accessibility=\(AXIsProcessTrusted()) screen=\(CGPreflightScreenCaptureAccess())")
fflush(stdout)
while readLine() != nil {}
