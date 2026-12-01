import Foundation
import SwiftUI
import UniformTypeIdentifiers

/// #EXP-2253 (interactions-round1.json composerDrop): a drop session's files
/// as local file URLs, in drop order. A drag carries FILES when one of its
/// items holds a file URL or any non-text representation (an image, a PDF,
/// a movie); a text or link drag is no file drag (the field's own). The
/// genUI Composer and the app's composer cards read drops through this one
/// reader.
public enum FileDrop {
    /// The types a file drop target registers for (`.item` takes the rest).
    public static let types: [UTType] = [.fileURL, .image, .item]

    /// Does this item carry a file?
    public static func isFile(_ provider: NSItemProvider) -> Bool {
        fileType(provider) != nil || provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
    }

    /// Does the drag carry at least one file?
    public static func carriesFiles(_ providers: [NSItemProvider]) -> Bool {
        providers.contains(where: isFile)
    }

    /// The item's file representation: its first image type, else its first
    /// type that is neither text nor a link.
    static func fileType(_ provider: NSItemProvider) -> UTType? {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        return types.first { $0.conforms(to: .image) }
            ?? types.first { !$0.conforms(to: .text) && !$0.conforms(to: .url) && $0 != .item && $0 != .data && $0 != .content }
    }

    /// The name a dropped file keeps: the item's suggested name with its
    /// type's extension (the hosts classify by extension), else `file.<ext>`.
    public static func fileName(suggested: String?, type: UTType?) -> String {
        let ext = type?.preferredFilenameExtension
        let base = suggested.flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 } ?? (type?.conforms(to: .image) == true ? "image" : "file")
        guard let ext, (base as NSString).pathExtension.isEmpty else { return base }
        return "\(base).\(ext)"
    }

    /// The drag's files as local copies (a fresh temp directory per drop),
    /// in drop order; an item that cannot be read is left out. On the main
    /// actor, where the drop session hands its items out.
    @MainActor
    public static func load(_ providers: [NSItemProvider]) async -> [URL] {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("file-drop-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var out: [URL] = []
        for (n, provider) in providers.enumerated() where isFile(provider) {
            if let url = await copy(provider, into: dir.appendingPathComponent("\(n)", isDirectory: true)) { out.append(url) }
        }
        return out
    }

    @MainActor
    private static func copy(_ provider: NSItemProvider, into dir: URL) async -> URL? {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let type = fileType(provider)
        let suggested = provider.suggestedName
        if let type {
            return await withCheckedContinuation { (done: CheckedContinuation<URL?, Never>) in
                _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, _ in
                    // The provider's file lives only for this callback: copy it out.
                    guard let url else { return done.resume(returning: nil) }
                    let name = fileName(suggested: suggested ?? url.deletingPathExtension().lastPathComponent, type: UTType(filenameExtension: url.pathExtension) ?? type)
                    let dest = dir.appendingPathComponent(name)
                    done.resume(returning: (try? FileManager.default.copyItem(at: url, to: dest)) != nil ? dest : nil)
                }
            }
        }
        return await withCheckedContinuation { (done: CheckedContinuation<URL?, Never>) in
            _ = provider.loadObject(ofClass: URL.self) { url, _ in
                guard let url, url.isFileURL else { return done.resume(returning: nil) }
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let dest = dir.appendingPathComponent(url.lastPathComponent)
                done.resume(returning: (try? FileManager.default.copyItem(at: url, to: dest)) != nil ? dest : nil)
            }
        }
    }
}

/// A drop target taking only drags that carry files: `targeted` follows a
/// file drag over the view (enter → true, exit or drop → false), a drop hands
/// the file items (drop order) to `perform`. A text drag passes untouched.
@MainActor
public struct FileDropDelegate: DropDelegate {
    let targeted: @MainActor (Bool) -> Void
    let perform: @MainActor ([NSItemProvider]) -> Void

    public init(targeted: @escaping @MainActor (Bool) -> Void, perform: @escaping @MainActor ([NSItemProvider]) -> Void) {
        self.targeted = targeted
        self.perform = perform
    }

    public func validateDrop(info: DropInfo) -> Bool {
        FileDrop.carriesFiles(info.itemProviders(for: FileDrop.types))
    }

    public func dropEntered(info: DropInfo) { targeted(true) }

    public func dropExited(info: DropInfo) { targeted(false) }

    public func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: .copy) }

    public func performDrop(info: DropInfo) -> Bool {
        targeted(false)
        let files = info.itemProviders(for: FileDrop.types).filter(FileDrop.isFile)
        guard !files.isEmpty else { return false }
        perform(files)
        return true
    }
}
