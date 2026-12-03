import SwiftUI
import AVKit
import ExponentialUIPrimitives

/// EXP-1676: THE FILLED play triangle of the media controls ×5 (Compose
/// `Glyph.Play`'s `M6 3l14 9-14 9z` in a 24 box), never Lucide's outline.
private struct FilledPlayGlyph: View {
    let size: CGFloat
    let color: Color

    var body: some View {
        Canvas { context, canvas in
            let u = min(canvas.width, canvas.height) / 24
            var path = Path()
            path.move(to: CGPoint(x: 6 * u, y: 3 * u))
            path.addLine(to: CGPoint(x: 20 * u, y: 12 * u))
            path.addLine(to: CGPoint(x: 6 * u, y: 21 * u))
            path.closeSubpath()
            context.fill(path, with: .color(color))
        }
        .frame(width: size, height: size)
    }
}

struct IconLeaf: View {
    let cx: LeafContext

    var body: some View {
        let name = cx.props.str("name").isEmpty ? "ui-icon-placeholder" : cx.props.str("name")
        // `color` (a `$color.<name>` token or the host's bound hex) wins over `tone`; unreadable = ignored.
        let toned = cx.props.str("tone").isEmpty ? cx.ink : (cx.tone(cx.props.str("tone")) ?? cx.ink)
        let color = cx.propColor(cx.props.str("color")) ?? toned
        ConceptIcon(name: name, size: max(1, min(cx.inner.width, cx.inner.height)), color: color, model: cx.model)
            .frame(width: cx.size.width, height: cx.size.height)
    }
}

/// `Avatar`: the image when the host resolves one (wearing the
/// `Avatar/image` ring), else initials (fixtures/avatar.json, #EXP-1629):
/// the hue key (#EXP-1754: the `seed`, else the trimmed `name`, which may be
/// an email) tints them from the palette, no key paints the `Avatar/fallback`
/// recipe's muted colours; the letters' size and weight are the recipe's.
struct AvatarLeaf: View {
    let cx: LeafContext

    var body: some View {
        let name = cx.props.str("name")
        let seed = AvatarFallback.hueKey(id: cx.props.str("seed"), name: name) ?? ""
        // #EXP-2224: an Avatar PART (CodeBlock's `blameAvatar`) sizes its letters by its own `size`.
        let fallback = cx.node.part != nil ? cx.part("Avatar", "fallback", props: cx.props) : cx.part("Avatar", "fallback")
        let image = cx.part("Avatar", "image")
        let size = min(cx.size.width, cx.size.height)
        let fs = fallback.px("fontSize") ?? (size / 2).rounded()
        let font = Font(TextFonts.font(family: fallback.fontFamily, weight: fallback.style.fontWeight ?? 400, size: fs) as CTFont)
        let fill = seed.isEmpty ? fallback.style.background : nil
        let ink = seed.isEmpty ? fallback.color : nil
        let src = cx.props.str("src")
        let request = src.isEmpty ? nil : cx.model.mediaRequest(src)
        Group {
            if let request {
                // The ring only once the picture paints: the loading /
                // failed placeholder is the plain initials.
                let ring = image.style.borderColor
                let ringWidth = image.style.borderWidth
                AvatarView(name: name, seed: seed, size: size, dark: cx.dark, font: font) {
                    MediaImage(request: request, options: cx.model.mediaPolicy, appFile: cx.model.appFile) { picture in
                        // The IDE's gpui-component Avatar: the picture sits
                        // inside the ring, so a translucent `$color.border`
                        // reads as a hairline over the ground.
                        let inset = ring == nil ? 0 : max(ringWidth, 0)
                        picture.resizable().scaledToFill()
                            .frame(width: max(size - 2 * inset, 0), height: max(size - 2 * inset, 0))
                            .clipShape(Circle())
                            .frame(width: size, height: size)
                            // #EXP-1629: the `image` part's fill under the
                            // picture AND the ring (border-box), as the
                            // IDE's avatar draws its `secondary` ground.
                            .background {
                                if let ground = image.style.background { Circle().fill(ground) }
                            }
                            .overlay {
                                if let ring, inset > 0 { Circle().strokeBorder(ring, lineWidth: inset) }
                            }
                    } placeholder: {
                        AvatarView(name: name, seed: seed, size: size, dark: cx.dark, fill: fill, ink: ink, font: font)
                    }
                }
            } else {
                AvatarView(name: name, seed: seed, size: size, dark: cx.dark, fill: fill, ink: ink, font: font)
            }
        }
        .frame(width: cx.size.width, height: cx.size.height)
    }
}

/// The placeholder an `Image` paints without a loadable source (or while
/// loading / after an error), the ×4 decision (EXP-1555): the `fallback`
/// part's muted fill with ONE static glyph centred, its `fallback` icon
/// (default `builtinIcons["Image.fallback"]`, Lucide `circle-dashed`) at
/// `$control.iconLg` in the part's muted foreground. No alt caption (the
/// alt is the accessibility label); carousel thumbnails and mosaic tiles
/// draw the same. The fill only where nothing behind the Image paints one
/// (web: a Mosaic tile's `muted`, a tinted cover box show through), and no
/// glyph under a Mosaic tile's `+N` scrim (Android's `ImagePlaceholder`).
struct ImagePlaceholder: View {
    let fill: Color
    let ink: Color
    let size: CGFloat
    var icon: String = BuiltinIcons.name("Image.fallback")
    var covered: Bool = false
    let model: SurfaceModel

    var body: some View {
        ZStack {
            fill
            if !covered { ConceptIcon(name: icon, size: size, color: ink, model: model) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// Does an ancestor of the Image paint a background?
    static func backdropPainted(_ cx: LeafContext) -> Bool {
        var i = cx.node.parent
        while let k = i {
            if cx.model.style(k).background != nil { return true }
            i = cx.model.node(k)?.parent
        }
        return false
    }

    /// Is the Image under a sibling overlay (a Mosaic tile's `more` scrim)?
    /// A macro's expanded nodes carry no `part` over the FFI, only their
    /// path id (`<tile>.more`), so the scrim is found by that.
    static func covered(_ cx: LeafContext) -> Bool {
        guard let p = cx.node.parent, let parent = cx.model.node(p) else { return false }
        return parent.children.contains { c in
            c != cx.index && cx.model.node(c).map { ($0.part == "more" || $0.id == "\(parent.id).more") && !$0.hidden } == true
        }
    }
}

/// #EXP-1926 (image-actions.json `imageSource`): a picture the host's source
/// rule does not load: a `.link` = THE Markdown link look (the
/// `Markdown/link` colour, underlined) in the picture's place, a press opens
/// it through the URL policy and the host; a `.text` = its text in the muted
/// ink (nothing when empty). Never fetched, no image menu.
struct ImageSourceText: View {
    let cx: LeafContext
    let source: ImageSource

    var body: some View {
        let model = cx.model
        Group {
            switch source {
            case .load:
                EmptyView()
            case let .link(href, text):
                let color = cx.part("Markdown", "link").color ?? cx.themeColor("primary") ?? cx.ink
                TextLabel(text, cx.textStyle, color: color, lines: 2, underline: true)
                    .contentShape(Rectangle())
                    .onTapGesture { model.openLink(href) }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(text)
                    .accessibilityAddTraits(.isLink)
            case let .text(text):
                if !text.isEmpty {
                    TextLabel(text, cx.textStyle, color: cx.themeColor("mutedForeground") ?? cx.ink, lines: 2)
                }
            }
        }
        .frame(width: cx.size.width, height: cx.size.height, alignment: .topLeading)
        .clipped()
    }
}

extension View {
    /// #EXP-1926: a RENDERED content picture under the host's image menu
    /// (`HostPlugin.imageMenu`): `onTap` = the picture's own tap (nil = the
    /// taps around it keep theirs). A long press on it claims the gesture,
    /// so an enclosing context Menu stands down (`pressMenu`: never merged).
    @ViewBuilder
    func hostImageMenu(_ model: SurfaceModel, src: String, alt: String, onTap: (() -> Void)? = nil) -> some View {
        if model.host.hasImageMenu, !src.isEmpty {
            // The claim rides OUTSIDE the host's menu: on the picture itself it
            // would win over the menu's own long press.
            model.host.imageMenu(model.imageTarget(src, alt: alt), onTap: onTap, content: AnyView(self))
                .simultaneousGesture(LongPressGesture(minimumDuration: 0.2).onEnded { _ in model.claimImagePress() })
        } else if let onTap {
            contentShape(Rectangle()).onTapGesture { onTap() }.accessibilityAddTraits(.isButton)
        } else {
            self
        }
    }
}

/// `Image`: the host-loaded picture fitted by `fit`; `focalX` / `focalY`
/// (0...1, 0.5 default) keep that point when the fit crops or letterboxes
/// (CSS `object-position`, gpui `focal_bounds`); the fallback placeholder
/// on no source, while loading and on error. `loading: lazy` loads when the
/// leaf first appears (a SwiftUI view only exists on screen anyway).
struct ImageLeaf: View {
    let cx: LeafContext

    var body: some View {
        let src = cx.props.str("src")
        let alt = cx.props.str("alt")
        // #EXP-1926: a source the host does not load = a link or its text.
        let source = src.isEmpty ? ImageSource.load : cx.model.imageSource(src, alt: alt)
        if source != .load {
            ImageSourceText(cx: cx, source: source)
        } else {
            picture(src: src, alt: alt)
        }
    }

    @ViewBuilder
    private func picture(src: String, alt: String) -> some View {
        let part = cx.part("Image", "fallback")
        let ink = part.color ?? cx.themeColor("mutedForeground") ?? cx.ink
        let fill = ImagePlaceholder.backdropPainted(cx) ? Color.clear : (part.style.background ?? cx.themeColor("muted") ?? cx.ink.opacity(0.08))
        let glyph = cx.control("iconLg", 24)
        let covered = ImagePlaceholder.covered(cx)
        let fallback = cx.props.str("fallback").isEmpty ? BuiltinIcons.name("Image.fallback") : cx.props.str("fallback")
        let request = src.isEmpty ? nil : cx.model.mediaRequest(src)
        let fit = cx.props.str("fit")
        let fx = CGFloat(min(1, max(0, cx.props.num("focalX") ?? 0.5)))
        let fy = CGFloat(min(1, max(0, cx.props.num("focalY") ?? 0.5)))
        let w = cx.size.width, h = cx.size.height
        Group {
            if let request {
                MediaImage(request: request, options: cx.model.mediaPolicy, appFile: cx.model.appFile) { image in
                    Self.fitted(image, fit: fit)
                        .alignmentGuide(HorizontalAlignment.leading) { d in fx * (d.width - w) }
                        .alignmentGuide(VerticalAlignment.top) { d in fy * (d.height - h) }
                        .frame(width: w, height: h, alignment: .topLeading)
                        // #EXP-1926: a rendered picture carries the host's image menu.
                        .hostImageMenu(cx.model, src: src, alt: alt)
                } placeholder: {
                    ImagePlaceholder(fill: fill, ink: ink, size: glyph, icon: fallback, covered: covered, model: cx.model)
                }
            } else {
                ImagePlaceholder(fill: fill, ink: ink, size: glyph, icon: fallback, covered: covered, model: cx.model)
            }
        }
        .frame(width: w, height: h)
        .clipped()
    }

    /// The image sized by `fit` (its own frame, before the focal placement).
    @ViewBuilder
    static func fitted(_ image: Image, fit: String) -> some View {
        switch fit {
        case "contain": image.resizable().scaledToFit()
        case "fill": image.resizable()
        case "none": image.fixedSize()
        case "scaleDown": image.resizable().scaledToFit()
        default: image.resizable().scaledToFill()
        }
    }
}

/// `m:ss` / `h:mm:ss`.
/// #FEED-324: a compact AudioPlayer's reserved clock text (web
/// `audioClockReserve`, gpui `audio_compact_clock`): the given length
/// twice, else `00:00 / 00:00`.
func audioClockReserve(_ durationMs: Double?) -> String {
    guard let d = durationMs, d > 0 else { return "00:00 / 00:00" }
    let t = formatDuration(d)
    return "\(t) / \(t)"
}

func formatDuration(_ ms: Double) -> String {
    let total = Int(max(0, ms / 1000).rounded())
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60)
    return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
}

/// `Video`: `src` plays through the policed media request (AVKit's player
/// with the platform's controls, `autoplay` = muted on appear); before that
/// the poster (or a dark tint), a play button and the duration. A denied
/// src stays that poster with an inert play glyph (React's sourceless
/// `<video>`).
struct VideoLeaf: View {
    let cx: LeafContext

    var body: some View {
        VideoFace(model: cx.model, src: cx.props.str("src"), poster: cx.props.str("poster"), autoplay: cx.props.flag("autoplay"), durationMs: cx.props.num("durationMs"), size: cx.size)
    }
}

/// The Video native's look and playback (VideoLeaf; #VAPP-258 a Markdown
/// video attachment: no poster, the play button).
struct VideoFace: View {
    let model: SurfaceModel
    let src: String
    var poster: String = ""
    var autoplay: Bool = false
    var durationMs: Double? = nil
    let size: CGSize
    @State private var playback = MediaPlayback(kind: .video)

    var body: some View {
        let request = src.isEmpty ? nil : model.mediaRequest(src)
        let key = request.map(MediaLoader.key)
        let posterRequest = poster.isEmpty ? nil : model.mediaRequest(poster)
        ZStack {
            Color.black.opacity(0.85)
            if let player = playback.player {
                VideoPlayer(player: player)
            } else {
                if let posterRequest {
                    MediaImage(request: posterRequest, options: model.mediaPolicy, appFile: model.appFile) { image in
                        image.resizable().scaledToFill()
                    } placeholder: {
                        Color.clear
                    }
                }
                Button {
                    Task { await playback.play(request, options: model.mediaPolicy) }
                } label: {
                    Circle().fill(Color.white.opacity(0.18)).frame(width: 44, height: 44).overlay {
                        if playback.loading {
                            ProgressView().controlSize(.small).tint(.white)
                        } else {
                            FilledPlayGlyph(size: 20, color: .white)
                        }
                    }
                }
                .buttonStyle(.plain)
                .disabled(request == nil || playback.loading)
                if let ms = durationMs {
                    Text(formatDuration(ms))
                        .font(.system(size: 12)).foregroundStyle(.white)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Color.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 4))
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                        .padding(.trailing, 8).padding(.bottom, 6)
                }
            }
        }
        .frame(width: size.width, height: size.height)
        .clipped()
        .task(id: key) {
            if autoplay, let request {
                await playback.play(request, muted: true, options: model.mediaPolicy)
            } else if playback.openedKey != key {
                playback.stop()
            }
        }
        .onDisappear { playback.stop() }
    }
}

/// `AudioPlayer`: the title line over a controls bar. `src` plays through
/// the policed media request: play / pause, the track fills with the
/// position (a press seeks), `elapsed / length` (the item's, else
/// `durationMs`). A denied src keeps the controls inert. #FEED-324 `size:
/// compact` = the play control and the clock only, the capsule sized to
/// them at the leading edge (a Row's trailing slot), the title its name.
struct AudioLeaf: View {
    let cx: LeafContext

    var body: some View {
        AudioFace(model: cx.model, title: cx.props.str("title"), src: cx.props.str("src"), durationMs: cx.props.num("durationMs").flatMap { $0 > 0 ? $0 : nil }, startMs: max(0, cx.props.num("startMs") ?? 0), peaks: (cx.props["peaks"]?.array ?? []).map(dataVizNumber), ink: cx.ink, font: cx.font, titleColor: cx.part("AudioPlayer", "track").color, size: cx.inner.size, rowHeight: cx.part("AudioPlayer", "controls", props: cx.props).px("height"), compact: cx.props.str("size") == "compact")
            .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

/// The AudioPlayer native's look and playback (AudioLeaf; #VAPP-258 a
/// Markdown audio attachment, its name the title).
struct AudioFace: View {
    let model: SurfaceModel
    let title: String
    let src: String
    var durationMs: Double? = nil
    /// #FEED-324 `startMs`: the clock until the first play, where it starts.
    var startMs: Double = 0
    /// Group D: the `peaks` waveform in place of the plain track.
    var peaks: [Double?] = []
    let ink: Color
    let font: Font
    var titleColor: Color? = nil
    let size: CGSize
    /// The `AudioPlayer/controls` recipe height; nil = `$control.row`.
    var rowHeight: CGFloat? = nil
    /// #FEED-324 `size: compact`: no title line, no track.
    var compact: Bool = false
    @State private var playback = MediaPlayback(kind: .audio)

    var body: some View {
        let request = src.isEmpty ? nil : model.mediaRequest(src)
        let key = request.map(MediaLoader.key)
        let muted = model.color("muted") ?? ink.opacity(0.1)
        let mutedFg = model.color("mutedForeground") ?? ink.opacity(0.6)
        let known = durationMs.map { $0 / 1000 }
        let length = playback.duration ?? known
        let position = playback.player == nil && !playback.loading ? startMs / 1000 : playback.time
        let progress = length.map { $0 > 0 ? min(1, position / $0) : 0 } ?? 0
        VStack(alignment: .leading, spacing: model.spacing("xs")) {
            if !title.isEmpty && !compact {
                Text(title).font(font).foregroundStyle(titleColor ?? ink).lineLimit(1)
            }
            HStack(spacing: 8) {
                Button {
                    if playback.playing { playback.pause() } else { Task { await playback.play(request, options: model.mediaPolicy, startSeconds: startMs / 1000) } }
                } label: {
                    Circle().fill(ink).frame(width: 28, height: 28).overlay {
                        if playback.loading {
                            ProgressView().controlSize(.mini).tint(model.color("background") ?? .white)
                        } else {
                            if playback.playing {
                                ConceptIcon(name: "pause", size: 14, color: model.color("background") ?? .white, model: model)
                            } else {
                                FilledPlayGlyph(size: 14, color: model.color("background") ?? .white)
                            }
                        }
                    }
                    // #EXP-2303: on a phone the 28 pt disc is hit over the
                    // touch target's height and to the middle of the gap
                    // (the seek bar beside it is the direct hit).
                    .contentShape(TouchTargetShape(base: Circle(), outsets: touchHitArea(width: 28, height: 28, formFactor: model.formFactor).map { TouchOutsets(horizontal: min($0.horizontal, 4), vertical: $0.vertical) }))
                }
                .buttonStyle(.plain)
                .disabled(request == nil || playback.loading)
                // The web's aria-label; compact hides the title line, so the control carries it.
                .accessibilityLabel(Text(model.builtinString(playback.playing ? "pause" : "play") + (compact && !title.isEmpty ? " \(title)" : "")))
                if !compact { GeometryReader { geo in
                    Group {
                        if peaks.isEmpty {
                            ZStack(alignment: .leading) {
                                Capsule().fill(mutedFg.opacity(0.35))
                                Capsule().fill(mutedFg).frame(width: geo.size.width * progress)
                            }
                            .frame(height: 4)
                        } else {
                            // Group D (fixtures/data-viz.json): the waveform bars, the played ones in the ink.
                            let w = geo.size.width
                            let rtl = model.isRTL
                            Canvas { ctx, _ in
                                for bar in DataViz.waveformBars(width: w, peaks: peaks, progress: progress) {
                                    let x = rtl ? w - bar.x - bar.width : bar.x
                                    let rect = CGRect(x: x, y: bar.y, width: bar.width, height: bar.height)
                                    ctx.fill(Path(roundedRect: rect, cornerRadius: bar.width / 2), with: .color(bar.played ? ink : mutedFg.opacity(0.35)))
                                }
                            }
                            .frame(height: DataViz.height)
                        }
                    }
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 0).onChanged { g in
                        // Group D: a press or drag seeks (x / width).
                        if !peaks.isEmpty { playback.seek(fraction: DataViz.seekFraction(x: model.isRTL ? geo.size.width - g.location.x : g.location.x, width: geo.size.width), fallbackDuration: known) }
                    }.onEnded { g in
                        playback.seek(fraction: DataViz.seekFraction(x: model.isRTL ? geo.size.width - g.location.x : g.location.x, width: geo.size.width), fallbackDuration: known)
                    })
                } }
                // #FEED-323: a failed source reads `mediaFailed` (a press retries), never silence.
                if playback.failed {
                    Text(model.builtinString("mediaFailed")).font(.system(size: 12)).foregroundStyle(model.color("destructive") ?? mutedFg)
                } else {
                    // #FEED-324: compact reserves its clock (web `data-reserve`), so the capsule keeps its width while the position ticks.
                    ZStack(alignment: .leading) {
                        if compact { Text(audioClockReserve(durationMs)).font(.system(size: 12)).hidden() }
                        Text("\(formatDuration(position * 1000)) / \(length.map { formatDuration($0 * 1000) } ?? "0:00")").font(.system(size: 12)).foregroundStyle(mutedFg)
                    }
                    .lineLimit(1)
                    .fixedSize(horizontal: compact, vertical: false)
                }
            }
            .padding(.leading, compact ? 2 : 8)
            .padding(.trailing, compact ? 10 : 8)
            .frame(height: rowHeight ?? model.control("row", SurfaceMeasurer.audioControlsHeight))
            .background(muted, in: Capsule())
        }
        .frame(width: size.width, height: size.height, alignment: .topLeading)
        .task(id: key) {
            if playback.openedKey != key { playback.stop() }
        }
        .onDisappear { playback.stop() }
    }
}

/// A JSON number only (no string or bool coercion: the TS `finite`).
func dataVizNumber(_ v: JSONValue?) -> Double? {
    if case let .number(n)? = v { return n }
    return nil
}

/// Group D: a Ring's arcs (`sweep`, `rings`) over `DataViz.ringArcs`.
func ringArcs(_ props: Props, size: Double, stroke: Double) -> DataViz.RingArcs {
    let rings = props["rings"]?.array?.compactMap(\.object).map { DataViz.RingSpec(value: dataVizNumber($0["value"]), max: dataVizNumber($0["max"]), tone: $0["tone"]?.string) }
    return DataViz.ringArcs(size: size, stroke: stroke, value: dataVizNumber(props["value"]), tone: props["tone"]?.string, sweep: dataVizNumber(props["sweep"]), rings: rings)
}

/// One arc of a Ring, clockwise from `start` degrees (12 o'clock = 0) over
/// `sweep`, mirrored in RTL, round caps.
private struct RingArcShape: Shape {
    let r: Double
    let start: Double
    let sweep: Double
    let rtl: Bool

    func path(in rect: CGRect) -> Path {
        var p = Path()
        let c = CGPoint(x: rect.midX, y: rect.midY)
        // SwiftUI angles: from 3 o'clock, `clockwise: false` = clockwise on screen.
        let from = rtl ? 180 - (start - 90) : start - 90
        let to = rtl ? from - sweep : from + sweep
        p.addArc(center: c, radius: r, startAngle: .degrees(from), endAngle: .degrees(to), clockwise: rtl)
        return p
    }
}

/// `Ring` (Group D, fixtures/data-viz.json): per ring a track arc and a
/// value arc (`sweep`, `rings`), round caps, no fill at 0; label centred.
struct RingLeaf: View {
    let cx: LeafContext

    var body: some View {
        let track = cx.part("Ring", "track")
        let stroke = track.px("borderWidth") ?? 2
        let trackColor = track.color ?? cx.ink.opacity(0.15)
        let label = cx.part("Ring", "label")
        let size = min(cx.size.width, cx.size.height)
        let arcs = ringArcs(cx.props, size: size, stroke: stroke)
        let style = StrokeStyle(lineWidth: stroke, lineCap: .round)
        ZStack {
            ZStack {
                ForEach(Array(arcs.rings.enumerated()), id: \.offset) { _, ring in
                    let fill = cx.part("Ring", "fill", props: cx.ownerProps.merging(["tone": .string(ring.tone)]) { _, b in b })
                    RingArcShape(r: ring.r, start: arcs.start, sweep: arcs.sweep, rtl: cx.rtl).stroke(trackColor, style: style)
                    if ring.fraction > 0 {
                        RingArcShape(r: ring.r, start: arcs.start, sweep: arcs.sweep * ring.fraction, rtl: cx.rtl).stroke(fill.color ?? cx.tone(ring.tone) ?? cx.ink, style: style)
                    }
                }
            }
            .frame(width: size, height: size)
            if !cx.props.str("label").isEmpty {
                Text(cx.props.str("label")).font(.system(size: label.px("fontSize") ?? 12)).foregroundStyle(label.color ?? cx.ink).lineLimit(1).fixedSize()
            }
        }
        .frame(width: cx.size.width, height: cx.size.height)
    }
}

/// `TreeGuides` (round 3, `layout.json` `treeGuideColumn` /
/// `treeGuideRadius` / `treeGuideBridge`): column `i`'s line has its LEFT
/// edge at `i·14 + 7`; the elbow = a vertical from `top − bridge` to the
/// row's centre, a 3 px ROUNDED corner, a stub to the column's right edge
/// (`i·14 + 14`); `tee` continues the vertical to the bottom; pass-through
/// columns run full height from `top − bridge`. The bridge is paint only:
/// the canvas overshoots the part's top so a Section's hairline divider
/// never breaks the line. Mirrored under RTL (gpui `tree_guides`).
struct TreeGuidesLeaf: View {
    let cx: LeafContext

    var body: some View {
        let depth = Int(max(cx.props.num("depth") ?? 0, 0))
        // The core fills `elbowAt`; a row it never saw (a lone root, a template item) draws no elbow.
        let elbowAt = cx.props.num("elbowAt").map { Int($0) } ?? -1
        let tee = cx.props.flag("tee")
        let pass = cx.props.list("passThrough").compactMap { $0.number.map { Int($0) } }
        let line = cx.part("TreeGuides", "line")
        let color = line.color ?? cx.ink.opacity(0.25)
        let lw = line.px("width") ?? 1
        let rtl = cx.rtl
        let geo = TreeGuideGeometry.self
        let bridge = geo.bridge
        let w = cx.size.width
        let h = cx.size.height
        Canvas { ctx, _ in
            for seg in geo.segments(depth: depth, elbowAt: elbowAt, tee: tee, passThrough: pass, height: h, lineWidth: lw) {
                var path = Path()
                switch seg {
                case let .vertical(x, from, to):
                    let px = rtl ? w - x - lw : x
                    path.addRect(CGRect(x: px, y: from + bridge, width: lw, height: to - from))
                    ctx.fill(path, with: .color(color))
                case let .elbow(x, mid, stubEnd):
                    // The corner and the stub: ONE stroked path, so the
                    // quarter-turn is round rather than mitred.
                    let dir: CGFloat = rtl ? -1 : 1
                    let cxl = (rtl ? w - x - lw : x) + lw / 2
                    let end = rtl ? w - stubEnd : stubEnd
                    let r = geo.radius
                    path.move(to: CGPoint(x: cxl, y: mid - r + bridge))
                    path.addQuadCurve(to: CGPoint(x: cxl + dir * r, y: mid + bridge), control: CGPoint(x: cxl, y: mid + bridge))
                    path.addLine(to: CGPoint(x: end, y: mid + bridge))
                    ctx.stroke(path, with: .color(color), lineWidth: lw)
                }
            }
        }
        // Taller by the bridge, bottom-aligned: the canvas starts `bridge`
        // px above the part (a frame does not clip).
        .frame(width: w, height: h + bridge)
        .frame(width: w, height: h, alignment: .bottom)
    }
}

/// The tree-guide geometry in the part's own coordinates (y = 0 is the
/// part's top; the bridge makes verticals start ABOVE it), shared by the
/// painter and the geometry test.
enum TreeGuideGeometry {
    static let column = SurfaceMeasurer.treeGuideColumn
    static let radius = SurfaceMeasurer.treeGuideRadius
    static let bridge = SurfaceMeasurer.treeGuideBridge

    enum Segment: Equatable {
        /// A `lineWidth`-wide vertical whose LEFT edge is at `x`.
        case vertical(x: CGFloat, from: CGFloat, to: CGFloat)
        /// The rounded corner from `(x, mid − radius)` into the stub that
        /// runs at `mid` to `stubEnd`.
        case elbow(x: CGFloat, mid: CGFloat, stubEnd: CGFloat)
    }

    static func segments(depth: Int, elbowAt: Int, tee: Bool, passThrough: [Int], height h: CGFloat, lineWidth: CGFloat = 1) -> [Segment] {
        var out: [Segment] = []
        let top = -bridge
        let mid = h / 2
        for i in 0..<max(depth, 0) {
            let x = CGFloat(i) * column + column / 2
            if passThrough.contains(i) {
                out.append(.vertical(x: x, from: top, to: h))
            }
            if i == elbowAt {
                let to = tee ? h : mid - radius
                if to > top { out.append(.vertical(x: x, from: top, to: to)) }
                out.append(.elbow(x: x, mid: mid, stubEnd: CGFloat(i + 1) * column))
            }
        }
        return out
    }
}

/// The Carousel dot strip, centred on the core's single-dot leaf.
struct CarouselIndicatorLeaf: View {
    let cx: LeafContext

    var body: some View {
        let count = Int(max(cx.props.num("count") ?? 0, 0))
        let page = Int(cx.props.num("page") ?? 0)
        let dot = cx.part("Carousel", "indicator")
        // The current dot = the recipe's `selected` state (neutral: primary),
        // the rest its base (neutral: border), like the gpui painter.
        let current = cx.part("Carousel", "indicator", states: ["selected"])
        // #EXP-2293: a dot is `height` tall and `width` wide (the selected
        // one may be a capsule), rounded to a pill.
        let size = dot.height ?? dot.width ?? 8
        let width = max(dot.width ?? size, size)
        let currentWidth = max(current.width ?? width, size)
        let gap = cx.spacing("xs")
        // #EXP-2303: on a phone a dot is hit over the touch target's height
        // and to the middle of each gap (the next dot is the direct hit).
        let hit = touchHitArea(width: size, height: size, formFactor: cx.model.formFactor).map { TouchOutsets(horizontal: min($0.horizontal, gap / 2), vertical: $0.vertical) }
        HStack(spacing: gap) {
            ForEach(0..<max(count, 0), id: \.self) { i in
                Button {
                    cx.model.carouselPage(cx.index, page: i)
                } label: {
                    Capsule().fill(i == page ? (current.style.background ?? cx.ink) : (dot.style.background ?? cx.ink.opacity(0.35))).frame(width: i == page ? currentWidth : width, height: size)
                        .contentShape(TouchTargetShape(base: Capsule(), outsets: hit))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(cx.model.builtinString("pageOf", ["page": .number(Double(i + 1)), "total": .number(Double(count))]))
                .accessibilityAddTraits(i == page ? [.isButton, .isSelected] : [.isButton])
            }
        }
        .frame(width: cx.size.width, height: cx.size.height)
    }
}

/// genUI round 4: a box's `backgroundImage` (style.json): the picture
/// loaded like an Image (the host's image-source rule, the media request),
/// cover (else contain) scaled and placed by the focal fractions (the
/// alignment guides land it at `PicturePaint.rect`); until it painted
/// (loading, failed, refused, no src) the `Image/fallback` fill, else
/// muted, never a glyph; the scrim over both. `paintedBox` clips it to the
/// box's corners, under the gradient and the border.
struct BackgroundPicture: View {
    let paint: PicturePaint
    let model: SurfaceModel
    let size: CGSize

    var body: some View {
        let w = size.width, h = size.height
        let request = model.imageSource(paint.src, alt: "") == .load ? model.mediaRequest(paint.src) : nil
        let fill = model.part("Image", "fallback", props: [:]).style.background ?? model.color("muted") ?? .clear
        let (fx, fy) = (min(1, max(0, paint.focalX)), min(1, max(0, paint.focalY)))
        ZStack(alignment: .topLeading) {
            if let request {
                MediaImage(request: request, options: model.mediaPolicy, appFile: model.appFile) { image in
                    ImageLeaf.fitted(image, fit: paint.contain ? "contain" : "cover")
                        .alignmentGuide(HorizontalAlignment.leading) { d in fx * (d.width - w) }
                        .alignmentGuide(VerticalAlignment.top) { d in fy * (d.height - h) }
                        .frame(width: w, height: h, alignment: .topLeading)
                } placeholder: {
                    fill
                }
            } else {
                fill
            }
            if let scrim = paint.scrim { scrim }
        }
        .frame(width: w, height: h)
        .clipped()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}
