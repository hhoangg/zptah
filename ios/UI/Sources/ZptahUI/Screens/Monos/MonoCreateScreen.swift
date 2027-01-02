import SwiftUI

/// The name, mascot and colour of a Mono, as S41 lays them out.
struct MonoLookPicker: View {
    @Binding var name: String
    @Binding var look: MonoLook
    var focus: FocusState<Bool>.Binding

    private static let colors: [(Color, String)] = [
        (MonoLook.blue, "Blue"), (MonoLook.red, "Red"), (MonoLook.yellow, "Yellow"), (MonoLook.green, "Green"), (MonoLook.pink, "Pink"),
        (MonoLook.purple, "Purple"), (MonoLook.teal, "Teal"), (MonoLook.orange, "Orange"), (MonoLook.violet, "Violet"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Name").type(.metaMedium, Tone.soft)
            TextField("Name your Mono", text: Binding(get: { name }, set: { name = String($0.prefix(40)) }))
                .type(.body)
                .submitLabel(.done)
                .focused(focus)
                .padding(.horizontal, 16)
                .frame(minHeight: 50)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(focus.wrappedValue ? Tone.accent : Tone.border, lineWidth: 1))
                .padding(.top, 7)
            Text("Look").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 14)
            VStack(spacing: 14) {
                ScrollViewReader { proxy in
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 4) {
                            ForEach(Mascot.allCases, id: \.self) { mascot in
                                let selected = mascot == look.mascot
                                Button { look.mascot = mascot } label: {
                                    PixelMono(MonoLook(mascot, look.color), size: 36)
                                        .frame(width: 44, height: 44)
                                        .background(selected ? Tone.raised : .clear, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(PressableStyle())
                                .accessibilityLabel(mascot.rawValue)
                                .accessibilityAddTraits(selected ? .isSelected : [])
                                .id(mascot)
                            }
                        }
                        .padding(.horizontal, 10)
                    }
                    .onAppear { proxy.scrollTo(look.mascot) }
                }
                HStack(spacing: 0) {
                    ForEach(Self.colors, id: \.1) { color, label in
                        let selected = color == look.color
                        Button { look.color = color } label: {
                            Circle().fill(color)
                                .frame(width: 28, height: 28)
                                .overlay { if selected { Circle().strokeBorder(Tone.text, lineWidth: 1.5).frame(width: 36, height: 36) } }
                                .frame(maxWidth: .infinity, minHeight: 36)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(PressableStyle())
                        .accessibilityLabel(label)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.horizontal, 11)
            }
            .padding(.top, 10)
            .padding(.bottom, 12)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .padding(.top, 8)
        }
    }
}

/// S41 New Mono.
struct MonoCreateScreen: View {
    let store: AppStore
    @State private var name = ""
    @State private var look = MonoLook(.dino, MonoLook.violet)
    @State private var chosen: Set<String> = []
    @State private var usesBrowser = false
    @State private var creating = false
    @State private var failure: String?
    @FocusState private var typing: Bool

    var body: some View {
        let offersBrowser = store.monosBackend?.canUsePasskey == true
        Page(title: "New Mono") {
            PixelMono(look, size: 80)
                .frame(width: 120, height: 120)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: 36, style: .continuous))
                .frame(maxWidth: .infinity)
                .padding(.top, 2)
            MonoLookPicker(name: $name, look: $look, focus: $typing).padding(.top, 18)
            Text("Projects it works in").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 14)
            if store.projectList.isEmpty {
                FootNote("This phone sees no projects, so the Mono starts without one.").padding(.top, 8).padding(.horizontal, 4)
            } else {
                RowGroup(store.projectList) { project in
                    let on = chosen.contains(project.id)
                    Button { if on { chosen.remove(project.id) } else { chosen.insert(project.id) } } label: {
                        ListRow(icon: .folder, title: project.name, trailing: .check(on))
                    }
                    .buttonStyle(RowButtonStyle())
                }
                .padding(.top, 8)
            }
            if offersBrowser {
                Card { SwitchRow(icon: .globe, title: "Use the browser", subtitle: "Choose a profile after you create it", isOn: $usesBrowser) }
                    .padding(.top, 18)
            }
            if let failure {
                Banner(icon: .warning, title: "Could not create the Mono", subtitle: failure, style: .danger).padding(.top, 14)
            }
        } footer: {
            Button("Create Mono", action: create)
                .buttonStyle(PillButtonStyle(height: 50))
                .disabled(creating || name.trimmingCharacters(in: .whitespaces).isEmpty || !store.canAnswerNow)
                .padding(.horizontal, Metric.margin)
                .padding(.bottom, 0)
        }
        .onAppear {
            if chosen.isEmpty, let first = store.projectList.first { chosen = [first.id] }
            if let draft = store.monoDraftName { name = draft }
        }
    }

    private func create() {
        guard let backend = store.monosBackend else { return }
        let projects = store.projectList.map(\.id).filter(chosen.contains)
        creating = true
        failure = nil
        Task {
            defer { creating = false }
            do {
                let chat = try await backend.createMono(name: name.trimmingCharacters(in: .whitespaces), look: look, projects: projects)
                store.path.removeAll { $0 == .monos(.create) }
                store.open(chat)
                if usesBrowser { store.path.append(.monos(.createBrowser(mono: chat.id))) }
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}

/// S167: the browser of a Mono just made. Turning it on takes a passkey.
struct MonoCreateBrowserScreen: View {
    let store: AppStore
    let mono: String
    @State private var browser: MonoBrowser?
    @State private var profile: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let summary = store.mono(mono)
        let name = summary?.name ?? "Mono"
        Page(title: "New Mono", subtitle: name) {
            if let summary { PixelMono(summary.look, size: 72).frame(maxWidth: .infinity).padding(.top, 4) }
            Text("Let \(name) use the browser").type(.title).frame(maxWidth: .infinity).multilineTextAlignment(.center).padding(.top, 16)
                .accessibilityAddTraits(.isHeader)
            Text("Use a profile kept for this Mono, without your personal or work accounts.").type(.body, Tone.soft)
                .frame(maxWidth: 320).frame(maxWidth: .infinity).multilineTextAlignment(.center).padding(.top, 8)
            Loading(store: store, load: { try await $0.browser(of: mono) }, value: $browser) { browser in
                SectionLabel(title: "Browser profile").padding(.top, 20)
                if browser.profiles.isEmpty {
                    Banner(icon: .computer, title: "No browser profile yet", subtitle: "Open Ardia on the computer first.", style: .warning)
                } else {
                    RowGroup(browser.profiles) { item in
                        Button { profile = item.id } label: {
                            ListRow(icon: .globe, title: item.name, subtitle: item.note, trailing: .check(item.id == (profile ?? browser.profiles.first?.id)))
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                    if store.showsStateGallery {
                        SectionLabel(title: "When there is none").padding(.top, 18)
                        Banner(icon: .computer, title: "No browser profile yet", subtitle: "Open Ardia on the computer first.", style: .warning)
                    }
                }
            }
        } footer: {
            VStack(spacing: 10) {
                if store.monosBackend?.canUsePasskey == true {
                    Button(action: turnOn) { Label { Text("Turn on with passkey") } icon: { Icon(.fingerprint, size: 18) } }
                        .buttonStyle(PillButtonStyle(height: 50))
                        .disabled(browser?.profiles.isEmpty != false || !store.canAnswerNow)
                } else {
                    FootNote("Turning the browser on needs your passkey, which this app cannot use yet. Do it on \(store.computer.name).")
                }
                Button("Not now") { dismiss() }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
            .padding(.horizontal, Metric.margin)
        }
    }

    private func turnOn() {
        guard let chosen = profile ?? browser?.profiles.first?.id else { return }
        store.monoChange("Browser is on") { backend in
            _ = try await backend.change(.profile(chosen), browserOf: mono)
            _ = try await backend.change(.enabled(true), browserOf: mono)
        }
        dismiss()
    }
}
