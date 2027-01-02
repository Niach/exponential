import Foundation
import XCTest

/// The push token's way into the app, read from its source: these tests have
/// no app to start.
final class PushStartOrderTests: XCTestCase {
    private func source(_ path: String) throws -> String {
        let ios = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: ios.appendingPathComponent(path), encoding: .utf8)
    }

    /// `AppDependencies` sets the delegate that gets the push token; before
    /// `FirebaseApp.configure()` that sets nothing, without an error.
    func testFirebaseStartsBeforeTheDependencies() throws {
        let code = try source("Exponential/ExponentialApp.swift")
            .split(separator: "\n").filter { !$0.trimmingCharacters(in: .whitespaces).hasPrefix("//") }
        let configure = code.indices.filter { code[$0].contains("FirebaseApp.configure()") }
        let build = code.indices.filter { code[$0].contains("AppDependencies()") }
        XCTAssertEqual(configure.count, 1)
        XCTAssertEqual(build.count, 1)
        XCTAssertLessThan(try XCTUnwrap(configure.first), try XCTUnwrap(build.first))
        // A property with a value would be built at a time SwiftUI chooses.
        XCTAssertTrue(code.contains { $0.contains("private var dependencies: AppDependencies") && !$0.contains("=") })
    }

    /// Firebase can't attach to the app delegate by itself that early.
    func testTheAppDelegateHandsOverTheDeviceToken() throws {
        XCTAssertTrue(try source("Exponential/UI/Navigation/AppShortcutItems.swift").contains("Messaging.messaging().apnsToken = deviceToken"))
    }

    /// Without it Firebase's first request crashes, in both apps.
    func testBothAppsLinkTheGzipCategory() throws {
        let project = try source("Project.swift")
        XCTAssertTrue(project.contains("let gzipCategory: SettingValue = \"$(inherited) -Wl,-u,_GULNSDataZlibErrorDomain\""))
        XCTAssertEqual(project.components(separatedBy: "\"OTHER_LDFLAGS\": gzipCategory").count - 1, 2)
    }
}
