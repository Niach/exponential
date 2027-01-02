import Foundation

private struct StoredModelJobs: Decodable {
    let jobs: [String: CardJSON]
}

private struct UpdateModelJobsInput: Encodable {
    let jobs: [String: CardJSON]
}

/// #AOS-4 (model-jobs.json STORAGE): the person's ONE model per job.
public final class ModelJobsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// The stored picks; none yet = empty.
    public func get(accountId: String) async throws -> [String: CardJSON] {
        let stored: StoredModelJobs? = try await trpc.query(accountId: accountId, path: "modelJobs.get")
        return stored?.jobs ?? [:]
    }

    /// One job's new pick; the others stay.
    public func update(accountId: String, job: String, pick: ModelJobs.Pick) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "modelJobs.update", input: UpdateModelJobsInput(jobs: [job: .object(pick)])
        )
    }
}
