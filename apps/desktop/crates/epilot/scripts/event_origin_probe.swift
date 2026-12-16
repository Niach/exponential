// #EXP-2805 PR 2: can a program's synthetic input pass for the person's own?
//
// Run ONLY on a throwaway Mac (GitHub's hosted runner, `check-desktop-macos`
// job `event-origin`): it posts mouse moves. It reports what this process
// may do (Accessibility, listen and post access) and, through listen-only
// taps at the HID and the session point, what each posted event's source
// fields read: plain, with its source pid forged to 0, and posted at the
// session point. The per-run yes would trust "the person was at the
// machine" only if a forged event can be told from a hardware one.
//
// Result (GitHub hosted macos-26, run 49691025339, 2026-12-16): the window
// server stamps the REAL poster's pid into `eventSourceUnixProcessID`, also
// when the event was posted with it forced to 0 (HID and session point);
// `eventSourceStateID` read 1 for all. Hardware events reading 0 is Apple's
// documented behaviour, checked on the release candidate.
import ApplicationServices
import CoreGraphics
import Foundation

setvbuf(stdout, nil, _IONBF, 0)
print("own pid=\(getpid())")
print("AXIsProcessTrusted=\(AXIsProcessTrusted())")
print("CGPreflightListenEventAccess=\(CGPreflightListenEventAccess())")
print("CGPreflightPostEventAccess=\(CGPreflightPostEventAccess())")

// The first tapped event, kept to re-post a copy of it (#EXP-2805 review:
// can a copy of someone else's event carry their pid?).
var captured: CGEvent? = nil
let mask = CGEventMask(1 << CGEventType.mouseMoved.rawValue)
func tap(_ location: CGEventTapLocation, _ name: String) -> Bool {
    let callback: CGEventTapCallBack = { _, type, event, info in
        let name = info.map { Unmanaged<NSString>.fromOpaque($0).takeUnretainedValue() } ?? "?"
        print(
            "tap \(name): type=\(type.rawValue) sourcePid=\(event.getIntegerValueField(.eventSourceUnixProcessID)) "
                + "stateID=\(event.getIntegerValueField(.eventSourceStateID)) userData=\(event.getIntegerValueField(.eventSourceUserData))"
        )
        if captured == nil, event.getIntegerValueField(.eventSourceUserData) == 1 {
            captured = event.copy()
        }
        return Unmanaged.passUnretained(event)
    }
    let info = Unmanaged.passRetained(name as NSString).toOpaque()
    guard let port = CGEvent.tapCreate(tap: location, place: .headInsertEventTap, options: .listenOnly, eventsOfInterest: mask, callback: callback, userInfo: info) else {
        print("tap \(name): not created (no listen access)")
        return false
    }
    CFRunLoopAddSource(CFRunLoopGetCurrent(), CFMachPortCreateRunLoopSource(nil, port, 0), .commonModes)
    CGEvent.tapEnable(tap: port, enable: true)
    print("tap \(name): listening")
    return true
}
let hid = tap(.cghidEventTap, "hid")
let session = tap(.cgSessionEventTap, "session")

func post(_ tag: Int64, at location: CGEventTapLocation, forgePid: Bool) {
    let source = CGEventSource(stateID: .hidSystemState)
    guard let event = CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: 100 + Double(tag), y: 100), mouseButton: .left) else {
        print("post \(tag): no event")
        return
    }
    event.setIntegerValueField(.eventSourceUserData, value: tag)
    if forgePid {
        event.setIntegerValueField(.eventSourceUnixProcessID, value: 0)
    }
    print("post \(tag): at=\(location == .cghidEventTap ? "hid" : "session") forgedPid0=\(forgePid) fieldBeforePost=\(event.getIntegerValueField(.eventSourceUnixProcessID))")
    event.post(tap: location)
}

DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
    post(1, at: .cghidEventTap, forgePid: false)
    post(2, at: .cghidEventTap, forgePid: true)
    post(3, at: .cgSessionEventTap, forgePid: true)
}
// A copy of a captured event, re-posted (its fields are what the tap saw).
DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) {
    guard let copy = captured?.copy() else {
        print("post 4: nothing captured to copy")
        return
    }
    copy.setIntegerValueField(.eventSourceUserData, value: 4)
    print("post 4: a re-posted copy, fieldBeforePost=\(copy.getIntegerValueField(.eventSourceUnixProcessID))")
    copy.post(tap: .cghidEventTap)
}

// IOHIDPostEvent (IOKit, deprecated): looked up at run time; a mouse move
// with zeroed event data at (300, 300).
DispatchQueue.main.asyncAfter(deadline: .now() + 1.8) {
    let handle = dlopen(nil, RTLD_NOW)
    guard let open = dlsym(handle, "NXOpenEventStatus"), let postSym = dlsym(handle, "IOHIDPostEvent") else {
        print("post 5: IOHIDPostEvent or NXOpenEventStatus is not available")
        return
    }
    typealias OpenFn = @convention(c) () -> UInt32
    typealias PostFn = @convention(c) (UInt32, UInt32, UInt64, UnsafeRawPointer, UInt32, UInt32, UInt32) -> Int32
    let connect = unsafeBitCast(open, to: OpenFn.self)()
    var data = [UInt8](repeating: 0, count: 128)
    // IOGPoint {Int16 x, Int16 y} packed into the 64-bit location argument's low bits.
    let location = UInt64(UInt16(300)) | (UInt64(UInt16(300)) << 16)
    let result = data.withUnsafeMutableBytes { bytes in
        unsafeBitCast(postSym, to: PostFn.self)(connect, 5, location, UnsafeRawPointer(bytes.baseAddress!), 2, 0, 0)
    }
    print("post 5: IOHIDPostEvent connect=\(connect) result=\(result) (its tap line, if any, has userData=0)")
}

DispatchQueue.main.asyncAfter(deadline: .now() + 3) {
    print("done (taps: hid=\(hid) session=\(session))")
    exit(0)
}
CFRunLoopRun()
