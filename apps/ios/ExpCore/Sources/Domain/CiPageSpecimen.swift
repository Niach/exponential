import Foundation

// The page every platform's shot renders: ci-page.json `scenario`, as the
// shared domain core holds it (#EXP-2453).
extension CiPage {
    public static let specimen: Input = dc(Input(runs: [], jobs: [], repos: [], pullRequests: [], sessions: [], runners: [], viewerId: "", now: "")) {
        Input(try ciPageScenario())
    }
}
