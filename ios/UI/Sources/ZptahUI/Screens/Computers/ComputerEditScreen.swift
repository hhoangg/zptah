import PhotosUI
import SwiftUI

/// S150: the name and look of a computer.
struct ComputerEditScreen: View {
    let store: AppStore
    let id: String
    @State private var look: ComputerLook?
    @State private var picked: PhotosPickerItem?
    @State private var picksImage = false
    @State private var picksEmoji = false
    @State private var saving = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let name = store.allComputers.first { $0.id == id }?.name ?? store.computer.name
        Page(title: name, subtitle: "Name and look") {
            if let look { form(look) }
        } footer: {
            Button("Save", action: save)
                .buttonStyle(PillButtonStyle(height: 50))
                .disabled(saving || look?.name.trimmingCharacters(in: .whitespaces).isEmpty != false)
                .padding(.horizontal, Metric.margin)
                .padding(.bottom, 10)
        }
        .task {
            guard look == nil, let backend = store.computersBackend else { return }
            await backend.loadComputers()
            look = backend.look(of: id)
        }
        .photosPicker(isPresented: $picksImage, selection: $picked, matching: .images)
        .onChange(of: picked) { _, item in
            guard let item else { return }
            picked = nil
            Task {
                if let data = try? await item.loadTransferable(type: Data.self), let small = Self.avatar(data) {
                    look?.avatar = .image(small)
                } else {
                    store.toast = "That picture could not be made small enough"
                }
            }
        }
        .bottomSheet(isPresented: $picksEmoji, height: 420) { emojiSheet }
    }

    @ViewBuilder private func form(_ look: ComputerLook) -> some View {
        let color = Color(hexString: ComputerLook.shownColor(look.color, id: id)) ?? Tone.accent
        preview(look, color: color)
            .frame(width: 80, height: 80)
            .background(color.opacity(0.16), in: RoundedRectangle(cornerRadius: 24, style: .continuous))
            .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
            .frame(maxWidth: .infinity)
            .padding(.top, 4)
            .accessibilityHidden(true)
        Text("Name").type(.metaMedium, Tone.soft).padding(.top, 16)
        TextField("Name", text: Binding(get: { look.name }, set: { self.look?.name = String($0.prefix(64)) }))
            .type(.body)
            .submitLabel(.done)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
            .padding(.top, 7)
        Text("64 characters at most.").type(.meta, Tone.muted).padding(.top, 7)
        SectionLabel(title: "Color").padding(.top, 14)
        HStack(spacing: 0) {
            ForEach(ComputerLook.colors, id: \.value) { swatch in
                let selected = look.color?.lowercased() == swatch.value
                Button { self.look?.color = swatch.value } label: {
                    Circle().fill(Color(hexString: swatch.value) ?? Tone.accent)
                        .frame(width: 30, height: 30)
                        .overlay { if selected { Circle().strokeBorder(Tone.text, lineWidth: 1.5).frame(width: 38, height: 38) } }
                        .frame(maxWidth: .infinity, minHeight: Metric.touch)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle())
                .accessibilityLabel(swatch.name)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 60)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        SectionLabel(title: "Avatar").padding(.top, 16)
        RowGroup([0, 1, 2], id: \.self) { index in
            Button {
                if index == 0 { picksImage = true } else if index == 1 { picksEmoji = true } else { self.look?.avatar = .initials }
            } label: {
                switch index {
                case 0: ListRow(icon: .image, title: "Upload an image")
                case 1: ListRow(icon: .smile, title: "Pick an emoji", value: emoji(look))
                default: ListRow(icon: .text, title: "Use initials", trailing: .none)
                }
            }
            .buttonStyle(RowButtonStyle())
        }
        Text("Every device of your account shows this name and look.").type(.meta, Tone.muted).padding(.top, 18)
    }

    private func emoji(_ look: ComputerLook) -> String? { if case .emoji(let emoji) = look.avatar { emoji } else { nil } }

    @ViewBuilder private func preview(_ look: ComputerLook, color: Color) -> some View {
        switch look.avatar {
        case .emoji(let emoji): Text(emoji).font(.system(size: 28))
        case .image(let data):
            if let image = UIImage(data: data) { Image(uiImage: image).resizable().scaledToFill() }
        case .keptImage: Icon(.image, size: 32).foregroundStyle(color)
        case .initials: Text(ComputerLook.initials(look.name)).type(.title, color)
        }
    }

    private var emojiSheet: some View {
        let choices = ["💻", "🖥️", "⌨️", "🗄️", "🏠", "🏢", "🚀", "⚡️", "🔥", "🌙", "☀️", "🌵", "🍀", "🍎", "🐧", "🦊", "🐙", "🦉", "🐝", "🎧", "🎨", "🧪", "🛠️", "📦"]
        return SheetScaffold(title: "Pick an emoji", onDone: { picksEmoji = false }) {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 6), spacing: 12) {
                ForEach(choices, id: \.self) { emoji in
                    Button {
                        look?.avatar = .emoji(emoji)
                        picksEmoji = false
                    } label: {
                        Text(emoji).font(.system(size: 30)).frame(maxWidth: .infinity, minHeight: Metric.touch)
                    }
                    .buttonStyle(PressableStyle())
                }
            }
        }
    }

    private func save() {
        guard let look, let backend = store.computersBackend else { return }
        saving = true
        Task {
            defer { saving = false }
            do {
                try await backend.save(look, of: id)
                store.succeeded = "Saved"
                store.toast = "Saved"
                dismiss()
            } catch {
                store.toast = error.localizedDescription
            }
        }
    }

    /// A square of 128 pixels as JPEG, within the 20 KiB the server takes.
    static func avatar(_ data: Data) -> Data? {
        guard let image = UIImage(data: data), image.size.width > 0, image.size.height > 0 else { return nil }
        let side: CGFloat = 128
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let scale = side / min(image.size.width, image.size.height)
        let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
        let square = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).image { _ in
            image.draw(in: CGRect(x: (side - size.width) / 2, y: (side - size.height) / 2, width: size.width, height: size.height))
        }
        return stride(from: 0.85, through: 0.25, by: -0.15).lazy.compactMap { square.jpegData(compressionQuality: $0) }.first { $0.count <= 20 * 1024 }
    }
}
