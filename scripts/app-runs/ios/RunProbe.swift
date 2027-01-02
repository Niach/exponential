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
        // Each time the main thread took no work for two seconds or more.
        let began = Date()
        Thread.detachNewThread {
            while true {
                let at = Date(), free = DispatchSemaphore(value: 0)
                DispatchQueue.main.async { free.signal() }
                free.wait(); let took = Date().timeIntervalSince(at)
                if took > 2, let line = String(format: "stall %.1f s, %.0f s after the start\n", took, at.timeIntervalSince(began)).data(using: .utf8) {
                    let path = dir + "/stalls"
                    if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
                    if let file = FileHandle(forWritingAtPath: path) { file.seekToEndOfFile(); file.write(line); try? file.close() }
                }
                usleep(200_000)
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
#endif
