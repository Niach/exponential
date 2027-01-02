import Foundation

/// Files a share as an issue (`IssueFiling`, #EXP-3045): its images and files
/// upload onto a draft first, one after the other (extension memory is tight),
/// and the create turns the draft into the issue, the images in its
/// description. One that can't be uploaded = no issue yet, and everything stays
/// on the page.
///
/// ONE submitter is retained for the whole compose session, which makes Create
/// resumable: what landed on the draft survives a failure, so a retry uploads
/// only the rest and never files a second issue.
@MainActor
final class ShareSubmitter {
    private let deps: ShareDependencies

    private struct Destination: Equatable {
        let accountId: String
        let teamId: String
        let boardId: String
    }

    private var destination: Destination?
    private var filing = IssueFiling()
    /// The last try's calls, to its destination.
    private var steps: IssueFiling.Steps?

    init(deps: ShareDependencies) {
        self.deps = deps
    }

    func submit(
        title: String, description: String, attachments: [ShareAttachment],
        accountId: String, teamId: String, boardId: String
    ) async throws -> IssueFiling.Outcome {
        let target = Destination(accountId: accountId, teamId: teamId, boardId: boardId)
        if let destination, destination.accountId != accountId || destination.teamId != teamId {
            // The last create may have gone through: then the share is done.
            if let steps, try await filing.becameIssue(steps: steps) {
                ScopeRecents.record(
                    ScopePicker.Entry(teamId: destination.teamId, boardId: destination.boardId),
                    accountId: destination.accountId, surface: .share
                )
                return .filed
            }
            // An upload belongs to its team.
            dropDraft()
            filing = IssueFiling()
        }
        destination = target

        let base = description.trimmingCharacters(in: .whitespacesAndNewlines)
        let titleText = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = titleText.isEmpty ? "Shared" : titleText
        let byId = Dictionary(uniqueKeysWithValues: attachments.map { ($0.id.uuidString, $0) })
        let deps = deps

        let steps = IssueFiling.Steps(
            saveDraft: { draftId in
                _ = try await deps.issueDraftsApi.upsert(
                    accountId: accountId,
                    UpsertIssueDraftInput(id: draftId, teamId: teamId, boardId: boardId, title: name, description: base)
                )
            },
            upload: { draftId, id in
                guard let item = byId[id] else { throw CancellationError() }
                let uploaded = try await deps.attachmentsApi.uploadDraft(
                    accountId: accountId, draftId: draftId, data: item.data,
                    filename: item.filename, contentType: item.contentType, asFile: !item.isImage
                )
                return IssueFiling.File(id: uploaded.id, url: uploaded.url)
            },
            remove: { id in
                try await deps.attachmentsApi.delete(accountId: accountId, attachmentId: id)
            },
            create: { draftId, urls in
                // The images in the share's order; the files are its Files.
                let images = attachments.filter(\.isImage).compactMap { urls[$0.id.uuidString] }
                let text = (base + images.map { "\n\n![](\($0))" }.joined()).trimmingCharacters(in: .whitespacesAndNewlines)
                _ = try await deps.issuesApi.create(
                    accountId: accountId,
                    CreateIssueInput(
                        boardId: boardId, title: name, description: text.isEmpty ? nil : text, draftId: draftId
                    )
                )
            },
            isGone: { $0.trpcErrorCode == "NOT_FOUND" },
            isFiled: { $0.trpcErrorCode == "CONFLICT" },
            isUnanswered: { $0.transportKind != nil },
            reason: { $0.trpcUserMessage }
        )
        self.steps = steps
        let outcome = try await filing.file(
            attachments.map { IssueFiling.Item(id: $0.id.uuidString, name: $0.filename) }, steps: steps
        )
        if outcome == .filed {
            // #EXP-2263 (scope-picker.json): a submitted share = the account's
            // share recents (the next share's default and chips).
            ScopeRecents.record(ScopePicker.Entry(teamId: teamId, boardId: boardId), accountId: accountId, surface: .share)
        }
        return outcome
    }

    /// Cancel after a failed upload: the draft goes too.
    func cancel() async {
        guard let delete = dropDraft() else { return }
        // Never holds the sheet open for long.
        let limit = Task {
            try? await Task.sleep(for: .seconds(2))
            delete.cancel()
        }
        await delete.value
        limit.cancel()
    }

    @discardableResult
    private func dropDraft() -> Task<Void, Never>? {
        guard filing.draftWritten, let destination else { return nil }
        let api = deps.issueDraftsApi
        let draftId = filing.draftId
        return Task { try? await api.delete(accountId: destination.accountId, id: draftId) }
    }
}
