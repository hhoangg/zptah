import PhotosUI
import SwiftUI

/// S83: theme, accent, the chat photo and "Monos only". All of it stays on this phone.
struct AppearanceScreen: View {
    let store: AppStore
    @State private var picksProject = false

    var body: some View {
        let look = Look.shared
        let projects = store.projectList.map(\.name)
        let withPhoto = projects.filter { ChatBackgrounds.shared.image($0) != nil }
        Page(title: "Appearance", subtitle: "Only on this phone") {
            VStack(alignment: .leading, spacing: 0) {
                BackgroundPreview.question
                HStack(spacing: 8) {
                    PixelMono(Preview.look, size: 18)
                    Text("Pixel").type(.metaMedium)
                }
                .padding(.leading, 16)
                .padding(.top, 14)
                Text("Done. The page uses the new colors now.").type(.labelRegular).padding(.horizontal, 16).padding(.top, 8)
                Text("See changes").type(.metaMedium, Tone.accent)
                    .padding(.horizontal, 20).frame(height: 30).background(Tone.accentFill, in: Capsule())
                    .padding(.leading, 16).padding(.top, 12)
            }
            .padding(.vertical, 14)
            .frame(maxWidth: .infinity, minHeight: 170, alignment: .topLeading)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("A preview of a chat")
            SectionLabel(title: "Theme").padding(.top, 14)
            themes(look)
            SectionLabel(title: "Accent").padding(.top, 14)
            accents(look)
            VStack(spacing: 0) {
                Button {
                    if projects.count == 1 { open(projects[0]) } else { picksProject = true }
                } label: {
                    ListRow(icon: .image, title: "Chat background", subtitle: "A photo behind one project",
                            value: withPhoto.isEmpty ? "None" : withPhoto.count == 1 ? withPhoto[0] : "\(withPhoto.count) projects")
                }
                .buttonStyle(RowButtonStyle())
                .disabled(projects.isEmpty)
                RowDivider()
                SwitchRow(icon: .bot, title: "Monos only", subtitle: "Hide projects and sessions on Home", isOn: Binding(get: { look.monosOnly }, set: { look.monosOnly = $0 }))
            }
            .modifier(Grouped())
            .padding(.top, 14)
            FootNote("Dark only for now.").padding(.top, 18)
        }
        .confirmationDialog("Chat background of which project?", isPresented: $picksProject, titleVisibility: .visible) {
            ForEach(projects, id: \.self) { project in Button(project) { open(project) } }
        }
    }

    private enum Preview {
        static let look = MonoLook(.ghost, MonoLook.yellow)
    }

    private func open(_ project: String) { store.path.append(.preferences(.chatBackground(project: project))) }

    private func themes(_ look: Look) -> some View {
        HStack(spacing: 5) {
            ForEach(ColorTheme.allCases, id: \.self) { theme in
                let selected = look.theme == theme
                Button {
                    look.theme = theme
                    look.accent = nil
                } label: {
                    VStack(spacing: 6) {
                        VStack(alignment: .leading, spacing: 6) {
                            RoundedRectangle(cornerRadius: 5).fill(Color(hex: theme.surface)).frame(width: 40, height: 14)
                            RoundedRectangle(cornerRadius: 5).fill(Color(hex: theme.accent)).frame(width: 24, height: 10)
                        }
                        .padding(.top, 8).padding(.leading, 6)
                        .frame(width: 52, height: 46, alignment: .topLeading)
                        .background(Color(hex: theme.background), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(selected ? Tone.text : Tone.border, lineWidth: 1))
                        Text(theme.name).type(.caption, selected ? Tone.text : Tone.muted).lineLimit(1).minimumScaleFactor(0.7)
                    }
                    .frame(maxWidth: .infinity)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle())
                .accessibilityLabel(theme.name)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(.horizontal, 10)
        .padding(.top, 12)
        .padding(.bottom, 14)
        .modifier(Grouped())
    }

    private func accents(_ look: Look) -> some View {
        HStack(spacing: 0) {
            ForEach(AccentColor.allCases, id: \.self) { accent in
                let selected = look.shownAccent == accent
                Button { look.accent = accent } label: {
                    Circle().fill(Color(hex: accent.hex)).frame(width: 30, height: 30)
                        .overlay { if selected { Circle().strokeBorder(Tone.text, lineWidth: 1.5).frame(width: 38, height: 38) } }
                        .frame(width: 49, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle())
                .accessibilityLabel(accent.rawValue.capitalized)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: 60)
        .modifier(Grouped())
    }
}

/// The sample question bubble of both previews.
enum BackgroundPreview {
    static var question: some View {
        Text("Make it calmer").type(.labelRegular)
            .padding(.horizontal, 22).frame(height: 38)
            .background(Tone.raised, in: Capsule())
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.trailing, 16)
    }
}

/// S218: the photo of one project.
struct ChatBackgroundScreen: View {
    let store: AppStore
    let project: String
    @State private var picked: PhotosPickerItem?
    @State private var picks = false
    @State private var failed = false

    var body: some View {
        let backgrounds = ChatBackgrounds.shared
        let image = backgrounds.image(project)
        Page(title: "Chat background", subtitle: project) {
            preview(image, opacity: backgrounds.opacity)
            VStack(spacing: 0) {
                Button { picks = true } label: { ListRow(icon: .image, title: image == nil ? "Choose a photo" : "Replace photo") }
                    .buttonStyle(RowButtonStyle())
                if image != nil {
                    RowDivider()
                    Button { backgrounds.remove(project); failed = false } label: { ListRow(icon: .trash, title: "Remove photo", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                        .buttonStyle(RowButtonStyle())
                }
            }
            .modifier(Grouped())
            .padding(.top, 16)
            if image != nil {
                HStack {
                    Text("Opacity").type(.metaMedium, Tone.soft)
                    Spacer()
                    Text("\(Int((backgrounds.opacity * 100).rounded()))%").type(.metaMedium, Tone.muted)
                }
                .padding(.horizontal, 4)
                .padding(.top, 18)
                slider(backgrounds).padding(.top, 13)
            }
            if failed || store.showsStateGallery {
                Banner(icon: .image, title: "That photo could not be used", subtitle: "Choose a PNG or JPEG image.", style: .danger).padding(.top, 19)
            }
            FootNote("Saved on this phone only.").padding(.top, 12)
        }
        .photosPicker(isPresented: $picks, selection: $picked, matching: .images)
        .onChange(of: picked) { _, item in
            guard let item else { return }
            Task {
                let data = try? await item.loadTransferable(type: Data.self)
                failed = data.map { !backgrounds.set($0, for: project) } ?? true
                picked = nil
            }
        }
    }

    private func preview(_ image: UIImage?, opacity: Double) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer(minLength: 0)
            BackgroundPreview.question
            HStack(spacing: 8) {
                PixelMono(MonoLook(.ghost, MonoLook.yellow), size: 18)
                Text("Pixel").type(.metaMedium)
            }
            .padding(.leading, 16)
            .padding(.top, 18)
            Text("Done. The page uses the new colors.").type(.labelRegular).padding(.horizontal, 16).padding(.top, 10)
        }
        .padding(.bottom, 26)
        .frame(maxWidth: .infinity, minHeight: 280, maxHeight: 280, alignment: .bottomLeading)
        .background {
            if let image { Image(uiImage: image).resizable().scaledToFill().opacity(opacity) }
        }
        .background(Tone.surface)
        .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(image == nil ? "A preview of a chat" : "A preview of a chat with the photo")
    }

    private func slider(_ backgrounds: ChatBackgrounds) -> some View {
        GeometryReader { space in
            let width = space.size.width
            let at = width * backgrounds.opacity
            ZStack(alignment: .leading) {
                Capsule().fill(Tone.rail).frame(height: 6)
                Capsule().fill(Tone.accent).frame(width: at, height: 6)
                Circle().fill(.white).frame(width: 22, height: 22).offset(x: min(max(0, at - 11), width - 22))
            }
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { backgrounds.setOpacity($0.location.x / width) })
        }
        .frame(height: 22)
        .accessibilityElement()
        .accessibilityLabel("Opacity")
        .accessibilityValue("\(Int((backgrounds.opacity * 100).rounded())) percent")
        .accessibilityAdjustableAction { direction in backgrounds.setOpacity(backgrounds.opacity + (direction == .increment ? 0.1 : -0.1)) }
    }
}
