import Foundation
import os

/// #EXP-2453 (as Android's #EXP-2452): the CI page's rows held by the domain
/// core across recomputes. A recompute is ONE call (`DcCiPageIndex.runs`,
/// #EXP-2665) carrying the filter, the clock and a patch of the rows that
/// changed since the last call, so a clock tick or a picker change crosses
/// no rows and a sync crosses the rows it changed.
extension CiPage {
    /// The rows the core holds for one screen (keep one per page).
    public final class Index: Sendable {
        private let core = DcCiPageIndex()
        /// The input the core holds (nil = unknown: send every table whole).
        private let last = OSAllocatedUnfairLock<Input?>(initialState: nil)

        public init() {}

        /// `CiPage.runsSnapshot` of `input`, over the rows the core holds.
        public func runs(_ input: Input, filter: RunsFilter, repositoryId: String? = nil) -> RunsSnapshot {
            let query = DcCiRunsQuery(filter: filter.dc, repositoryId: repositoryId, now: input.now)
            return last.withLock { last in
                let was = last
                // A failure leaves the core unknown: the next call sends every table whole.
                last = nil
                let made: DcCiRunsSnapshot
                do {
                    made = try core.runs(query: query, patch: Self.patch(input, was))
                } catch DcError.Stale {
                    guard let whole = try? core.runs(query: query, patch: Self.patch(input, nil)) else { return .empty }
                    made = whole
                } catch {
                    assertionFailure("domain core: \(error)")
                    return .empty
                }
                last = input
                return RunsSnapshot(made)
            }
        }

        static func patch(_ input: Input, _ was: Input?) -> DcCiPagePatch {
            DcCiPagePatch(
                viewerId: input.viewerId == was?.viewerId ? nil : input.viewerId,
                runs: edit(input.runs, was?.runs) { DcCiRunsPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                jobs: edit(input.jobs, was?.jobs) { DcCiJobsPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                repos: edit(input.repos, was?.repos) { DcCiReposPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                pullRequests: edit(input.pullRequests, was?.pullRequests) {
                    DcCiPullRequestsPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3)
                },
                sessions: edit(input.sessions, was?.sessions) { DcCiSessionsPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                runners: edit(input.runners, was?.runners) { DcCiRunnersPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                users: edit(input.users, was?.users) { DcCiUsersPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                trains: edit(input.trains, was?.trains) { DcCiTrainsPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3) },
                trainEvents: edit(input.trainEvents, was?.trainEvents) {
                    DcCiTrainEventsPatch(order: $0, removed: $1, rows: $2.map(\.dc), at: $3)
                }
            )
        }

        /// One table's patch (nil = unchanged), from ONE walk over the old and
        /// new rows: the changed rows in place when the ids kept their places;
        /// edits (removed ids, new rows at their index, changed rows) when a
        /// few rows arrived or left and the rest kept their order; else the
        /// whole order + the new and changed rows. `make` = (order, removed,
        /// rows, at).
        static func edit<T: Identified, P>(
            _ rows: [T], _ was: [T]?, _ make: ([String]?, [String], [T], [Int64]) -> P
        ) -> P? {
            guard let was else { return make(rows.map(\.id), [], rows, []) }
            if rows.count == was.count, zip(rows, was).allSatisfy({ $0.id == $1.id }) {
                let changed = zip(rows, was).filter { $0 != $1 }.map(\.0)
                return changed.isEmpty ? nil : make(nil, [], changed, Array(repeating: -1, count: changed.count))
            }
            if let (removed, out, at) = merge(rows, was) { return make(nil, removed, out, at) }
            // A move: the whole order, and every row the core does not hold as is.
            let before = Dictionary(was.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            let out = rows.filter { before[$0.id] != $0 }
            return make(rows.map(\.id), [], out, [])
        }

        /// The usual sync without hashing a table: one walk over both lists,
        /// looking `lookahead` rows ahead at a mismatch; nil = not that shape.
        static func merge<T: Identified>(_ rows: [T], _ was: [T]) -> ([String], [T], [Int64])? {
            let lookahead = 8
            var removed: [String] = []
            var out: [T] = []
            var at: [Int64] = []
            var i = 0
            var j = 0
            while i < rows.count || j < was.count {
                if i < rows.count, j < was.count, rows[i].id == was[j].id {
                    if rows[i] != was[j] {
                        out.append(rows[i])
                        at.append(-1)
                    }
                    i += 1
                    j += 1
                    continue
                }
                let inserted = j < was.count
                    ? (1...lookahead).first { k in i + k < rows.count && rows[i + k].id == was[j].id }
                    : rows.count - i
                let gone = i < rows.count
                    ? (1...lookahead).first { k in j + k < was.count && rows[i].id == was[j + k].id }
                    : was.count - j
                if let inserted, gone.map({ inserted <= $0 }) ?? true {
                    for _ in 0..<inserted {
                        out.append(rows[i])
                        at.append(Int64(i))
                        i += 1
                    }
                } else if let gone {
                    for _ in 0..<gone {
                        removed.append(was[j].id)
                        j += 1
                    }
                } else {
                    return nil
                }
            }
            // An id inserted here that also left elsewhere is a move: not this shape.
            if !removed.isEmpty {
                let left = Set(removed)
                if zip(out, at).contains(where: { $1 >= 0 && left.contains($0.id) }) { return nil }
            }
            return (removed, out, at)
        }
    }
}

/// A synced row with its primary key (what a patch matches rows by).
protocol Identified: Equatable {
    var id: String { get }
}

extension CiPage.Run: Identified {}
extension CiPage.Job: Identified {}
extension CiPage.Repo: Identified {}
extension CiPage.Pr: Identified {}
extension CiPage.Session: Identified {}
extension CiPage.Runner: Identified {}
extension CiPage.User: Identified {}
extension CiPage.Train: Identified {}
extension CiPage.TrainEvent: Identified {}
