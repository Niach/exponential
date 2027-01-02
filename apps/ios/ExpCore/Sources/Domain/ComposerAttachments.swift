import Foundation

/// #EXP-1841 (fixtures/composer-attachments.json, model = pure
/// `src/composer-attachments.ts`): THE attachment strip of EVERY composer ×4
/// (a new chat's, a session's, an agent chat's, the Assistant's, an app
/// editor's) and its positional `[Image #N]` placeholders (EXP-698). Pure:
/// the strip is a list of kinds; classifying a picked file (type, size)
/// stays the platform's, so `add` arrives already classified.
/// The ONE implementation of the marker edits: `SteerImageMessage`'s
/// `insertImageMarker` / `renumberImageMarkers` forward here.
public enum ComposerAttachments {
    public enum Kind: String, Equatable, Sendable {
        case image
        case file
    }

    public enum Pick: String, Equatable, Sendable {
        case image
        case file
        case rejected
    }

    /// #EXP-2900: images and files TOGETHER cap at the contract's
    /// `sessionsSend.maxAttachments` (TS `COMPOSER_MAX_ATTACHMENTS`).
    public static let maxAttachments = SteerImageMessage.maxAttachments

    /// A strip that caps each kind on its own instead of the shared
    /// `maxAttachments`: the decision card's answer (#EXP-2324, plan-card.json
    /// `answerAttachmentsCaps`, which the server checks), whose overflow
    /// toasts its own copy once. Not part of composer-attachments.json.
    public struct KindCaps: Equatable, Sendable {
        public let images: Int
        public let files: Int
        public let toast: String

        public init(images: Int, files: Int, toast: String) {
            self.images = images
            self.files = files
            self.toast = toast
        }
    }

    /// The rejection toasts ×4.
    public static let rejectedToast = SteerImageMessage.attachmentRejectedMessage
    public static let imageCapToast = SteerImageMessage.imagesFullMessage
    public static let fileCapToast = SteerImageMessage.filesFullMessage

    private static let markerRegex = try! NSRegularExpression(
        pattern: SteerImageMessage.imageMarkerPattern
    )

    public static func imageMarker(_ index: Int) -> String {
        SteerImageMessage.imageMarker(index)
    }

    // MARK: - an issue's description

    /// A new issue's description from the composer's text: every `[Image #N]`
    /// goes, each run of them with the spaces and tabs around it one space
    /// (the files ride as the issue's Files). Lines without one keep their
    /// spacing. Desktop's `strip_image_markers`.
    public static func issueDescription(_ text: String) -> String {
        text
            .components(separatedBy: "\n")
            .map { line in
                let without = line.replacingOccurrences(
                    of: "[ \\t]*(?:\(SteerImageMessage.imageMarkerPattern)[ \\t]*)+", with: " ", options: .regularExpression
                )
                return without == line
                    ? line : without.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
            }
            .joined(separator: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // MARK: - insert

    /// Drops `[Image #index]` at `caret`, space-separated from whatever it
    /// lands against. Returns the new draft and the caret behind the insertion.
    /// Offsets are UTF-16 code units, matching what `UITextView`/`NSString`
    /// hand back (web counts UTF-16 too).
    public static func insertImageMarker(
        text: String, caret: Int, index: Int
    ) -> (text: String, caret: Int) {
        let ns = text as NSString
        let at = max(0, min(caret, ns.length))
        let before = ns.substring(to: at)
        let after = ns.substring(from: at)
        let marker = imageMarker(index)
        let lead = !before.isEmpty && !endsWithWhitespace(before) ? " " : ""
        let trail = !after.isEmpty && !startsWithWhitespace(after) ? " " : ""
        return (
            text: "\(before)\(lead)\(marker)\(trail)\(after)",
            caret: at + (lead as NSString).length + (marker as NSString).length
                + (trail as NSString).length
        )
    }

    // MARK: - renumber

    /// Removing the `removedIndex`-th image renumbers the draft: its own
    /// markers go, and every higher one slides down one. Only a line that
    /// LOST a marker gets the gap it left tidied; untouched lines keep their
    /// spacing.
    public static func renumberImageMarkers(_ text: String, removedIndex: Int) -> String {
        renumberWithCaret(text, removedIndex: removedIndex, caret: 0).text
    }

    /// `renumberImageMarkers` with the caret carried along (the X keeps it
    /// where it was): it moves left by what the removal took out before it,
    /// so a caret right behind the removed placeholder lands where it began.
    /// A caret INSIDE a marker counts as at that marker's start. UTF-16
    /// offsets, like `insertImageMarker`.
    public static func renumberWithCaret(
        _ text: String, removedIndex: Int, caret: Int
    ) -> (text: String, caret: Int) {
        let whole = text as NSString
        var at = max(0, min(caret, whole.length))
        for match in markerRegex.matches(in: text, range: NSRange(location: 0, length: whole.length)) {
            let start = match.range.location
            if at > start, at < start + match.range.length { at = start }
        }
        let removedMarker = imageMarker(removedIndex)
        var out: [String] = []
        var lineStart = 0
        var mappedCaret = 0
        var outOffset = 0
        for line in whole.components(separatedBy: "\n") {
            let ns = line as NSString
            let local = at >= lineStart && at <= lineStart + ns.length ? at - lineStart : -1
            var dropped = false
            let next = NSMutableString()
            var cursor = 0
            var mapped = -1
            for match in markerRegex.matches(in: line, range: NSRange(location: 0, length: ns.length)) {
                let start = match.range.location
                if local >= cursor, local <= start, mapped == -1 { mapped = next.length + (local - cursor) }
                next.append(ns.substring(with: NSRange(location: cursor, length: start - cursor)))
                // A number that does not fit `Int` is prose (see
                // `SteerImageMessage.markers`), copied through untouched.
                if let raw = Int(ns.substring(with: match.range(at: 1))) {
                    if raw == removedIndex {
                        dropped = true
                    } else if raw > removedIndex {
                        next.append(imageMarker(raw - 1))
                    } else {
                        next.append(ns.substring(with: match.range))
                    }
                } else {
                    next.append(ns.substring(with: match.range))
                }
                cursor = start + match.range.length
                if local == cursor, mapped == -1 { mapped = next.length }
            }
            if local >= cursor, mapped == -1 { mapped = next.length + (local - cursor) }
            next.append(ns.substring(from: cursor))
            var tidied = next as String
            if dropped {
                let collapsed = collapseRuns(tidied, at: mapped)
                tidied = collapsed.text
                mapped = collapsed.at
                tidied = trimmingTrailingSpacesAndTabs(tidied)
                mapped = min(mapped, (tidied as NSString).length)
                if line.hasPrefix(removedMarker) {
                    let before = (tidied as NSString).length
                    tidied = trimmingLeadingSpacesAndTabs(tidied)
                    mapped = max(0, mapped - (before - (tidied as NSString).length))
                }
            }
            if local != -1, mapped != -1 { mappedCaret = outOffset + mapped }
            out.append(tidied)
            outOffset += (tidied as NSString).length + 1
            lineStart += ns.length + 1
        }
        return (out.joined(separator: "\n"), mappedCaret)
    }

    // MARK: - stage

    public struct Staged: Equatable, Sendable {
        /// The strip after the add.
        public let strip: [Kind]
        /// For each `add` entry: true when it joined the strip.
        public let taken: [Bool]
        /// The draft with one marker per TAKEN image at the caret.
        public let text: String
        /// The caret behind the last inserted marker (unchanged without one).
        public let caret: Int
        /// Picks refused for size or type (`rejected`).
        public let rejected: Int
        /// Images that found the strip full.
        public let overflow: Int
        /// Files that found the strip full.
        public let fileOverflow: Int

        public init(
            strip: [Kind], taken: [Bool], text: String, caret: Int,
            rejected: Int, overflow: Int, fileOverflow: Int
        ) {
            self.strip = strip
            self.taken = taken
            self.text = text
            self.caret = caret
            self.rejected = rejected
            self.overflow = overflow
            self.fileOverflow = fileOverflow
        }

        /// The toasts this stage owes, in order.
        public var toasts: [String] {
            ComposerAttachments.toasts(rejected: rejected, overflow: overflow, fileOverflow: fileOverflow)
        }
    }

    public static func imageCount(_ strip: [Kind]) -> Int {
        strip.filter { $0 == .image }.count
    }

    /// Stages a pick onto the strip. The image count BEFORE the add is the
    /// numbering base: image #1 is the strip's first IMAGE (files carry no
    /// marker and never count). Images and files share ONE room
    /// (`maxAttachments`); `kindCaps` (the decision card's answer) caps each
    /// kind on its own instead.
    public static func stage(
        strip input: [Kind], add: [Pick], text: String, caret: Int, kindCaps: KindCaps? = nil
    ) -> Staged {
        let base = imageCount(input)
        var room = max(0, maxAttachments - input.count)
        var imageRoom = max(0, (kindCaps?.images ?? 0) - base)
        var fileRoom = max(0, (kindCaps?.files ?? 0) - (input.count - base))
        var rejected = 0
        var overflow = 0
        var fileOverflow = 0
        var strip = input
        var taken: [Bool] = []
        var draft = text
        var at = max(0, min(caret, (text as NSString).length))
        var number = base
        for kind in add {
            switch kind {
            case .rejected:
                rejected += 1
                taken.append(false)
            case .image:
                guard kindCaps == nil ? room > 0 : imageRoom > 0 else {
                    overflow += 1
                    taken.append(false)
                    continue
                }
                if kindCaps == nil { room -= 1 } else { imageRoom -= 1 }
                strip.append(.image)
                taken.append(true)
                number += 1
                let inserted = insertImageMarker(text: draft, caret: at, index: number)
                draft = inserted.text
                at = inserted.caret
            case .file:
                guard kindCaps == nil ? room > 0 : fileRoom > 0 else {
                    fileOverflow += 1
                    taken.append(false)
                    continue
                }
                if kindCaps == nil { room -= 1 } else { fileRoom -= 1 }
                strip.append(.file)
                taken.append(true)
            }
        }
        return Staged(
            strip: strip, taken: taken, text: draft, caret: at,
            rejected: rejected, overflow: overflow, fileOverflow: fileOverflow
        )
    }

    // MARK: - drop

    /// The strip's X. An image's markers leave the draft and every higher one
    /// slides down, so the numbers keep matching the strip; a file has none.
    /// The caret stays where it was (`renumberWithCaret`). An out-of-range
    /// position is a no-op.
    public static func drop(
        strip: [Kind], at: Int, text: String, caret: Int
    ) -> (strip: [Kind], text: String, caret: Int) {
        let caret = max(0, min(caret, (text as NSString).length))
        guard strip.indices.contains(at) else { return (strip, text, caret) }
        var next = strip
        let kind = next.remove(at: at)
        guard kind == .image else { return (next, text, caret) }
        let number = imageCount(Array(strip.prefix(at))) + 1
        let renumbered = renumberWithCaret(text, removedIndex: number, caret: caret)
        return (next, renumbered.text, renumbered.caret)
    }

    // MARK: - toasts

    /// The toasts a stage owes, in order. With `kindCaps` any overflow
    /// toasts that strip's own copy, once.
    public static func toasts(
        rejected: Int, overflow: Int, fileOverflow: Int, kindCaps: KindCaps? = nil
    ) -> [String] {
        var toasts: [String] = []
        if rejected > 0 { toasts.append(rejectedToast) }
        if let kindCaps {
            if overflow > 0 || fileOverflow > 0 { toasts.append(kindCaps.toast) }
            return toasts
        }
        if overflow > 0 { toasts.append(imageCapToast) }
        if fileOverflow > 0 { toasts.append(fileCapToast) }
        return toasts
    }

    // MARK: - String helpers

    private static func endsWithWhitespace(_ text: String) -> Bool {
        text.last.map { $0.isWhitespace } ?? false
    }

    private static func startsWithWhitespace(_ text: String) -> Bool {
        text.first.map { $0.isWhitespace } ?? false
    }

    private static func isSpaceOrTab(_ unit: unichar) -> Bool { unit == 0x20 || unit == 0x09 }

    /// `/[ \t]{2,}/g → " "`: a run of two or more spaces/tabs becomes ONE
    /// space; a lone space or tab is left exactly as it is. Maps `at` (UTF-16):
    /// a caret inside a run (past its first character) lands behind the
    /// single space.
    private static func collapseRuns(_ text: String, at: Int) -> (text: String, at: Int) {
        let units = Array(text.utf16)
        var out: [unichar] = []
        var mapped = at >= units.count ? -1 : at
        var i = 0
        while i < units.count {
            if isSpaceOrTab(units[i]) {
                var j = i
                while j < units.count, isSpaceOrTab(units[j]) { j += 1 }
                if j - i >= 2 {
                    if at == i { mapped = out.count } else if at > i, at <= j { mapped = out.count + 1 }
                    out.append(0x20)
                    i = j
                    continue
                }
            }
            if at == i { mapped = out.count }
            out.append(units[i])
            i += 1
        }
        return (String(utf16CodeUnits: out, count: out.count), mapped == -1 ? out.count : mapped)
    }

    private static func trimmingTrailingSpacesAndTabs(_ text: String) -> String {
        var units = Array(text.utf16)
        while let last = units.last, isSpaceOrTab(last) { units.removeLast() }
        return String(utf16CodeUnits: units, count: units.count)
    }

    private static func trimmingLeadingSpacesAndTabs(_ text: String) -> String {
        let units = Array(text.utf16)
        let lead = units.prefix(while: isSpaceOrTab).count
        return String(utf16CodeUnits: Array(units[lead...]), count: units.count - lead)
    }
}
