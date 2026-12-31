import ExpCore
import ExpUI
import GRDB
import SwiftUI

// #AOS-4 (settings-nav.json page `model-jobs`, model-jobs.json): Settings ›
// Models, the person's ONE model per job, picked from the logins and local
// models of their own computers. The document is the shared one; a pick is
// saved at once.
@MainActor
@Observable
final class ModelJobsSettingsModel {
    let accountId: String
    /// The stored picks; nil until loaded.
    private(set) var jobs: [String: CardJSON]?
    private(set) var loadFailed = false
    /// deviceId → the private `ui` items of the person's computers.
    private var locals: [String: [DeviceModels.Item]] = [:]
    private var devices: [DeviceEntity] = []
    /// Last write wins: only a job's newest write may revert it.
    @ObservationIgnored private var saves: [String: Int] = [:]

    init(accountId: String) {
        self.accountId = accountId
    }

    /// nil = loading.
    var rows: [ModelJobs.Row]? {
        guard let jobs else { return nil }
        let fleet = ModelJobs.fleet(devices.map { device in
            ModelJobs.Device(
                agentAccounts: device.agentAccounts.flatMap { CardJSON(jsonText: $0) },
                models: locals[device.deviceId].map(Self.report)
            )
        })
        return ModelJobs.view(jobs: jobs, accounts: fleet.accounts, locals: fleet.locals)
    }

    private static func report(_ items: [DeviceModels.Item]) -> CardJSON {
        .object(["items": .array(items.map {
            .object(["id": .string($0.id), "kind": .string($0.kind), "state": .string($0.state)])
        })])
    }

    func load(deps: AppDependencies) async {
        loadFailed = false
        // Without them the page only lacks the local models.
        let devicesApi = deps.devicesApi
        let account = accountId
        async let reported = try? devicesApi.privateModels(accountId: account)
        do {
            let stored = try await deps.modelJobsApi.get(accountId: accountId)
            locals = await reported ?? [:]
            jobs = stored
        } catch {
            loadFailed = true
        }
    }

    func observe(deps: AppDependencies) async {
        guard let me = deps.auth.userId(forAccountId: accountId),
              let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in try DeviceEntity.fetchAll(db) }
        do {
            for try await rows in observation.values(in: pool) {
                devices = rows.filter { $0.userId == me && $0.spaceHostId == nil }
            }
        } catch {}
    }

    /// The option `key` of `job`'s picker.
    func pick(job: String, key: String, deps: AppDependencies, toaster: Toaster) {
        guard let row = rows?.first(where: { $0.job == job }), row.value != key || jobs?[job] == nil,
              let option = row.options.first(where: { $0.key == key }) else { return }
        save(job: job, pick: option.pick, deps: deps, toaster: toaster)
    }

    private func save(job: String, pick: ModelJobs.Pick, deps: AppDependencies, toaster: Toaster) {
        guard let before = jobs else { return }
        let previous = before[job]
        jobs?[job] = .object(pick)
        let seq = (saves[job] ?? 0) + 1
        saves[job] = seq
        let accountId = accountId
        Task {
            do {
                try await deps.modelJobsApi.update(accountId: accountId, job: job, pick: pick)
            } catch {
                // Only this pick goes back, and only while no newer one replaced it.
                if saves[job] == seq { jobs?[job] = previous }
                toaster.error(
                    FeedbackStates.Errors.title(verb: "update", thing: "the model"),
                    description: error.trpcUserMessage,
                    action: ToastAction(label: FeedbackStates.Errors.retry) {
                        Task { @MainActor in self.save(job: job, pick: pick, deps: deps, toaster: toaster) }
                    }
                )
            }
        }
    }
}

struct ModelJobsSettingsPage: View {
    let accountId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.toaster) private var toaster
    @Environment(\.settingsFilter) private var filter
    @State private var model: ModelJobsSettingsModel
    @State private var surface = CiSurfaceHandle()

    init(accountId: String) {
        self.accountId = accountId
        _model = State(initialValue: ModelJobsSettingsModel(accountId: accountId))
    }

    var body: some View {
        SettingsPageScaffold(
            title: SettingsNav.page("model-jobs")?.label ?? ModelJobs.Copy.title,
            description: SettingsDialog.pageHead("model-jobs").description
        ) {
            if let rows = model.rows {
                let shown = rows.filter { filter?.matches($0.title, description: $0.subtitle) ?? true }
                if !shown.isEmpty {
                    document(shown)
                }
            } else if model.loadFailed {
                VStack(spacing: 12) {
                    Text(FeedbackStates.Errors.title(verb: "load", thing: "your models"))
                        .font(.expSubheadline)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    GlassPill(FeedbackStates.Errors.retry, icon: AppIcons.uiRefresh, mode: .action {
                        Task { await model.load(deps: deps) }
                    })
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
                .glassSection()
                .settingsChrome()
            } else {
                SkeletonRows(rows: 2, rowHeight: 22, dot: false, dividers: false)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .glassSection()
                    .settingsChrome()
            }
        }
        .task(id: accountId) { await model.load(deps: deps) }
        .task(id: accountId) { await model.observe(deps: deps) }
    }

    private func document(_ rows: [ModelJobs.Row]) -> some View {
        let data = ModelJobs.data(rows)
        return CiSurface(
            surfaceId: "settings-model-jobs", tree: ModelJobs.tree(rows), data: data, handle: surface,
            liftsLayers: true
        ) { name, context, payload in
            // The popup's open / close fires `change {open}` with no value.
            guard name == ModelJobs.pickEvent, let key = payload?["value"]?.stringValue,
                  let job = context?["job"]?.stringValue else { return }
            model.pick(job: job, key: key, deps: deps, toaster: toaster)
        }
        // The surface seeds its data once: a row that joins, or a refused
        // pick that goes back, is written into it.
        .onChange(of: data) { _, next in
            if let jobs = next["jobs"] { surface.setData("/jobs", jobs) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .preference(key: SettingsRowCountKey.self, value: rows.count)
        .settingsBand()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("settings-model-jobs")
    }
}
