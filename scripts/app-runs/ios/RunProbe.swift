#if DEBUG
import ExpCore
import Foundation
import UIKit

/// DEBUG only, built in by app.sh: the run's made-up keys and a few commands.
enum RunProbe {
    private static var env: [String: String] { ProcessInfo.processInfo.environment }

    nonisolated(unsafe) private static var ring: SealedKeyRing?
    static func keys(_ ring: SealedKeyRing) {
        self.ring = ring
        guard let path = env["EXP_RUN_KEYS"], let data = FileManager.default.contents(atPath: path),
              let map = try? JSONDecoder().decode([String: [String: String]].self, from: data) else { return }
        ring.add(map.values.compactMap { entry in
            var text = entry["secret"]!.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
            while text.count % 4 != 0 { text += "=" }
            return Data(base64Encoded: text).map { (rootId: entry["root"]!, epoch: 1, secret: $0) }
        })
    }

    private static func footprint() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        _ = withUnsafeMutablePointer(to: &info) { p in
            p.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
        }
        return Double(info.phys_footprint) / 1_048_576
    }

    /// Commands the test writes into `EXP_RUN_DIR/cmd`; answers go to `EXP_RUN_DIR/log`.
    @MainActor static func start(_ deps: AppDependencies) {
        guard let dir = env["EXP_RUN_DIR"] else { return }
        func log(_ s: String) {
            let url = URL(fileURLWithPath: dir + "/log")
            let old = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
            try? (old + s + "\n").write(to: url, atomically: true, encoding: .utf8)
        }
        log("start \(deps.auth.authenticatedAccountIds.count) accounts")
        // The test tool has the app print each system log line, and the app then
        // waits for the tool to read it. What is measured here is the app.
        dup2(open("/dev/null", O_WRONLY), 2)
        MainWatch.start(dir + "/stalls", main: mach_thread_self())
        // Whether files can be read, and when the system said so.
        Task { @MainActor in
            let began = Date(); var was = UIApplication.shared.isProtectedDataAvailable
            @MainActor func note(_ what: String) { log(String(format: "%@, %.1f s after the start", what, Date().timeIntervalSince(began))) }
            note("files readable: \(was)")
            for (name, what) in [(UIApplication.protectedDataDidBecomeAvailableNotification, "told: readable"), (UIApplication.protectedDataWillBecomeUnavailableNotification, "told: soon not readable"),
                                 (UIApplication.didEnterBackgroundNotification, "background"), (UIApplication.didBecomeActiveNotification, "active")] {
                NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { _ in MainActor.assumeIsolated { note(what) } }
            }
            while true {
                try? await Task.sleep(nanoseconds: 100_000_000)
                let now = UIApplication.shared.isProtectedDataAvailable
                if now != was { was = now; note("files readable: \(now)") }
            }
        }
        Task { @MainActor in
            while true {
                try? await Task.sleep(nanoseconds: 50_000_000)
                guard let cmd = try? String(contentsOfFile: dir + "/cmd", encoding: .utf8) else { continue }
                try? FileManager.default.removeItem(atPath: dir + "/cmd")
                let p = cmd.split(separator: " ").map(String.init)
                let account = deps.auth.activeAccountId ?? ""
                switch p[0] {
                case "signout":
                    let at = Date()
                    if let id = deps.auth.activeAccountId {
                        deps.signOutChatStore(accountId: id)
                        await deps.syncManager.signOut(accountId: id)
                        deps.auth.removeAccount(id: id)
                        deps.db.closePool(forAccountId: id)
                        DatabaseManager.deleteFiles(forAccountId: id)
                    }
                    log("signout \(Int(Date().timeIntervalSince(at) * 1000)) ms")
                case "forget":
                    ring?.removeAll(); log("forgot")
                case "measure":
                    let before = footprint(), at = Date()
                    let peak = Task.detached { () -> Double in
                        var top = 0.0
                        while !Task.isCancelled { top = max(top, footprint()); usleep(2000) }
                        return top
                    }
                    do {
                        let copy = try await SealedFiles.shared!.open(accountId: account, attachmentId: p[1])
                        let took = Date().timeIntervalSince(at)
                        let size = (try? FileManager.default.attributesOfItem(atPath: copy.url.path)[.size] as? Int) ?? 0
                        peak.cancel()
                        log(String(format: "measure %d bytes %.3f s, memory %.0f MB before, %.0f MB peak", size, took, before, await peak.value))
                    } catch { peak.cancel(); log("measure failed \(error)") }
                default: break
                }
            }
        }
    }
}

/// Writes down each time the main thread took no work for half a second or
/// more: when, where it stood meanwhile, and how much of it it was running.
/// "blocked … stall" from two seconds on, "short" below. Every five seconds:
/// how long it has been running since the start.
enum MainWatch {
    static func start(_ path: String, main: thread_t) {
        FileManager.default.createFile(atPath: path, contents: nil)
        let began = Date()
        func write(_ line: String) {
            guard let file = FileHandle(forWritingAtPath: path), let data = (line + "\n").data(using: .utf8) else { return }
            file.seekToEndOfFile(); file.write(data); try? file.close()
        }
        Thread.detachNewThread {
            var told = 0.0
            while true {
                let at = Date(), free = DispatchSemaphore(value: 0), cpu = used(main).cpu, since = at.timeIntervalSince(began)
                if since - told >= 5 { told = since; write(String(format: "total %.2f s running, %.0f s after the start", cpu, since)) }
                DispatchQueue.main.async { free.signal() }
                var n = 0, last = "", first = ""
                while free.wait(timeout: .now() + (n == 0 ? 0.5 : n == 1 ? 1.5 : n < 6 ? 2 : 10)) == .timedOut {
                    n += 1; if n > 40 { continue }
                    let asleep = Date(); usleep(50_000); let late = Date().timeIntervalSince(asleep) - 0.05
                    var load = [0.0, 0, 0]; getloadavg(&load, 3)
                    let now = used(main), where_ = stack(main)
                    let line = String(format: "  at %.1f s: %@, %.1f s of it running, this thread %.1f s late, load %.0f", Date().timeIntervalSince(at), now.state, now.cpu - cpu, late, load[0])
                    if n == 1 { first = line + "\n" + where_; last = where_; continue }
                    if n == 2 { write(String(format: "blocked %.0f s after the start", since)); write(first) }
                    write(line); if where_ != last { write(where_); last = where_ }
                }
                let took = Date().timeIntervalSince(at), ran = used(main).cpu - cpu
                if n == 1 { write(String(format: "short %.1f s, %.0f s after the start, %.1f s of it running", took, since, ran)); write(first) }
                if n > 1 { write(String(format: "stall %.1f s, %.0f s after the start, %.1f s of it running", took, since, ran)) }
                usleep(100_000)
            }
        }
    }

    private static func used(_ thread: thread_t) -> (cpu: Double, state: String) {
        var info = thread_basic_info(), count = mach_msg_type_number_t(MemoryLayout<thread_basic_info>.size / MemoryLayout<integer_t>.size)
        _ = withUnsafeMutablePointer(to: &info) { p in
            p.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { thread_info(thread, thread_flavor_t(THREAD_BASIC_INFO), $0, &count) }
        }
        let s = Double(info.user_time.seconds + info.system_time.seconds) + Double(info.user_time.microseconds + info.system_time.microseconds) / 1_000_000
        return (s, info.run_state == TH_STATE_RUNNING ? "running" : info.run_state == TH_STATE_WAITING ? "waiting" : "state \(info.run_state)")
    }

    private static func stack(_ thread: thread_t) -> String {
        #if arch(arm64)
        // Nothing may be allocated while the thread is held.
        let frames = UnsafeMutablePointer<UInt>.allocate(capacity: 64); defer { frames.deallocate() }
        var n = 0, state = arm_thread_state64_t(), count = mach_msg_type_number_t(MemoryLayout<arm_thread_state64_t>.size / 4)
        guard thread_suspend(thread) == KERN_SUCCESS else { return "  ?" }
        let got = withUnsafeMutablePointer(to: &state) { p in
            p.withMemoryRebound(to: natural_t.self, capacity: Int(count)) { thread_get_state(thread, thread_state_flavor_t(ARM_THREAD_STATE64), $0, &count) }
        }
        if got == KERN_SUCCESS {
            frames[0] = UInt(state.__pc); frames[1] = UInt(state.__lr); n = 2
            var fp = UInt(state.__fp)
            while n < 64, fp != 0, fp & 7 == 0 {
                var pair: (UInt, UInt) = (0, 0), size: vm_size_t = 0
                let ok = withUnsafeMutablePointer(to: &pair) { vm_read_overwrite(mach_task_self_, vm_address_t(fp), 16, vm_address_t(UInt(bitPattern: $0)), &size) }
                guard ok == KERN_SUCCESS, pair.1 != 0 else { break }
                frames[n] = pair.1; n += 1
                guard pair.0 > fp else { break }
                fp = pair.0
            }
        }
        thread_resume(thread)
        return (0..<n).map { i in
            var d = Dl_info(), a = frames[i] & 0x0000_000f_ffff_ffff
            if i > 0, a > 0 { a -= 1 }
            guard dladdr(UnsafeRawPointer(bitPattern: a), &d) != 0, let f = d.dli_fname else { return "    ?" }
            let image = URL(fileURLWithPath: String(cString: f)).lastPathComponent
            return "    \(image) \(d.dli_sname.map { String(cString: $0).prefix(150) } ?? "?")"
        }.joined(separator: "\n")
        #else
        return "  ?"
        #endif
    }
}
#endif
