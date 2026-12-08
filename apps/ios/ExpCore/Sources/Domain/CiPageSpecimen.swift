import Foundation

// The page every platform's shot renders: ci-page.json `scenario`, as the
// shared domain core holds it (#EXP-2453).
extension CiPage {
    public static let specimen: Input = dc(Input(runs: [], jobs: [], repos: [], pullRequests: [], sessions: [], runners: [], viewerId: "", now: "")) {
        Input(try ciPageScenario())
    }

    /// #EXP-2580: ci-page.json `specimenFlakes`, the registry the CI
    /// specimens' Merge queue draws over `scenario` (`CiPageTests` pins it).
    public static let specimenFlakes: [Flake] = [
        Flake(repositoryId: "repo-engine", name: "desktop", flakes: 16, lastSeenAt: "2027-01-15T08:00:00.000Z"),
        Flake(repositoryId: "repo-mobile", name: "web / unit (2/4)", flakes: 4, lastSeenAt: "2027-01-14T08:00:00.000Z"),
        Flake(repositoryId: "repo-engine", name: "ede", flakes: 4, lastSeenAt: "2027-01-15T09:00:00.000Z"),
        Flake(repositoryId: "repo-engine", name: "android", flakes: 1, lastSeenAt: "2027-01-10T08:00:00.000Z"),
    ]

    /// `specimen` with `specimenFlakes` (the `ci` / `ci-queue` / `repo-runs` shots).
    public static var specimenWithFlakes: Input {
        var input = specimen
        input.flakes = specimenFlakes
        return input
    }
}
