import SwiftUI

/// A page on top of a chat or a tab: the floating header, content that scrolls under it, and an optional bar at the
/// bottom. Every pushed page of parts 3.4 and 3.5 uses it.
struct Page<Content: View, Footer: View>: View {
    let title: String
    var subtitle: String?
    var action: (icon: IconName, label: String, run: () -> Void)?
    var scrolls = true
    /// In place of leaving the page, for a page that asks first. The swipe from the edge is then off.
    var back: (() -> Void)?
    @ViewBuilder let content: Content
    @ViewBuilder let footer: Footer

    var body: some View {
        Group {
            if scrolls {
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) { content }
                        .frame(maxWidth: 640, alignment: .leading)
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, Metric.margin)
                        .padding(.top, 8)
                        .padding(.bottom, 24)
                }
                .scrollBounceBehavior(.basedOnSize)
            } else {
                VStack(alignment: .leading, spacing: 0) { content }
                    .padding(.horizontal, Metric.margin)
                    .padding(.top, 10)
                    .frame(maxWidth: 640, maxHeight: .infinity, alignment: .top)
                    .frame(maxWidth: .infinity)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            // A page that does not scroll has nothing to fade out under the header.
            PageHeader(title: title, subtitle: subtitle, action: action, back: back).background { if scrolls { HeaderFade() } }
        }
        // Behind the bar too, or the words that scroll under it show between and through its buttons. In a stack, which has
        // no size when there is no bar: a background on the bare footer covers a page without one.
        .safeAreaInset(edge: .bottom, spacing: 0) { VStack(spacing: 0) { footer }.background(Tone.background) }
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack(back == nil)
    }
}

extension Page where Footer == EmptyView {
    init(title: String, subtitle: String? = nil, action: (icon: IconName, label: String, run: () -> Void)? = nil, scrolls: Bool = true, @ViewBuilder content: () -> Content) {
        self.init(title: title, subtitle: subtitle, action: action, scrolls: scrolls, back: nil, content: content, footer: { EmptyView() })
    }
}

/// Views side by side that move to the next line when they do not fit: reply chips, session chips.
struct FlowRow: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(subviews, width: proposal.width ?? .infinity)
        return CGSize(width: rows.map(\.width).max() ?? 0, height: rows.map(\.height).reduce(0, +) + spacing * CGFloat(max(0, rows.count - 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        // The bounds are the size asked for above, rounded to pixels: without the half point a full row can wrap here
        // and not there, and is then drawn over what follows.
        for row in arrange(subviews, width: bounds.width + 0.5) {
            var x = bounds.minX
            for (view, size) in row.views {
                view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> [(views: [(LayoutSubview, CGSize)], width: CGFloat, height: CGFloat)] {
        var rows: [(views: [(LayoutSubview, CGSize)], width: CGFloat, height: CGFloat)] = []
        for view in subviews {
            let size = view.sizeThatFits(ProposedViewSize(width: width, height: nil))
            if let last = rows.indices.last, rows[last].width + spacing + size.width <= width {
                rows[last].views.append((view, size))
                rows[last].width += spacing + size.width
                rows[last].height = max(rows[last].height, size.height)
            } else {
                rows.append(([(view, size)], size.width, size.height))
            }
        }
        return rows
    }
}

/// A short chip on a surface: a suggested reply, the model of a session.
struct Chip: View {
    let label: String
    var icon: IconName?
    var chosen = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if chosen { Icon(.check, size: 16).foregroundStyle(Tone.accent) }
                if let icon { Icon(icon, size: 16) }
                Text(label).type(.label).lineLimit(1)
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 36)
            .background(Tone.surface, in: Capsule())
            .touchTarget(height: 36)
        }
        .buttonStyle(PressableStyle())
    }
}

/// Text in a fixed-width font on a surface: code, a command and its output, a diagram's source.
struct CodeBlock: View {
    let text: String
    var color: Color = Tone.soft

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(text).type(.code, color).textSelection(.enabled).fixedSize(horizontal: true, vertical: true)
                .padding(.horizontal, 14).padding(.vertical, 12)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
    }
}

/// A card that opens something: a tile with an icon, two lines, a chevron.
struct OpenCard: View {
    let icon: IconName
    let title: String
    let note: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Icon(icon, size: 22)
                    .frame(width: 44, height: 44)
                    .background(Tone.raised, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).type(.row).lineLimit(1)
                    Text(note).type(.meta, Tone.muted).lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Icon(.chevronRight, size: 18).foregroundStyle(Tone.faint)
            }
            .padding(.leading, 12)
            .padding(.trailing, 16)
            .frame(minHeight: 68)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowButtonStyle())
        .background(Tone.surface)
        .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

/// Sends text to another app: a file written for the moment, shared with the system sheet.
public struct ShareFile {
    private static var folder: URL { FileManager.default.temporaryDirectory.appendingPathComponent("share", isDirectory: true) }

    /// Removes every file shared so far.
    public static func clear() { try? FileManager.default.removeItem(at: folder) }

    static func remove(_ url: URL) { try? FileManager.default.removeItem(at: url) }

    static func url(name: String, data: Data) -> URL? {
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent(name.replacingOccurrences(of: "/", with: "-"))
        do { try data.write(to: url, options: [.atomic, .completeFileProtection]) } catch { return nil }
        return url
    }
}
