import SwiftUI

/// S50: what a Mono may do in the browser. Only what the computer lets a phone change is offered: without a passkey
/// that is taking something away.
struct MonoBrowserScreen: View {
    let store: AppStore
    let mono: String
    @State private var browser: MonoBrowser?
    @State private var reload = 0
    @State private var sites: Sites?
    @State private var turningOff = false

    enum Sites: String, Identifiable { case blocked, allowed; var id: String { rawValue } }

    var body: some View {
        Page(title: "Browser", subtitle: store.mono(mono)?.name) {
            Loading(store: store, key: reload, load: { try await $0.browser(of: mono) }, value: $browser) { browser in content(browser) }
        }
        .bottomSheet(item: $sites, height: { _ in 520 }) { sites in sitesSheet(sites) }
        .confirmationDialog("Turn the browser off?", isPresented: $turningOff, titleVisibility: .visible) {
            Button("Turn off", role: .destructive) { apply(.enabled(false)) }
        } message: {
            Text("Turning it on again needs your passkey, on \(store.computer.name).")
        }
    }

    private var passkey: Bool { store.monosBackend?.canUsePasskey == true }

    private func allowed(_ change: MonoBrowserChange, _ browser: MonoBrowser) -> Bool {
        store.canAnswerNow && (passkey || !change.raises(browser))
    }

    private func content(_ browser: MonoBrowser) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Card {
                if allowed(.enabled(!browser.enabled), browser) {
                    SwitchRow(icon: .globe, title: "Use the browser", isOn: Binding(get: { browser.enabled }, set: { on in
                        if !on, !passkey { turningOff = true } else { apply(.enabled(on)) }
                    }))
                } else {
                    ListRow(icon: .globe, title: "Use the browser", value: browser.enabled ? "On" : "Off", trailing: .none)
                }
                RowDivider()
                if allowed(.profile(""), browser), browser.profiles.count > 0 {
                    Menu {
                        ForEach(browser.profiles) { profile in Button(profile.name) { apply(.profile(profile.id)) } }
                    } label: {
                        ListRow(icon: .account, title: "Browser profile", value: browser.profileName)
                    }
                } else {
                    ListRow(icon: .account, title: "Browser profile", value: browser.profileName.isEmpty ? "None" : browser.profileName, trailing: .none)
                }
            }
            SectionLabel(title: "Trust level").padding(.top, 18)
            RowGroup(BrowserTrust.allCases, id: \.self) { trust in
                let row = ListRow(icon: trust == .readOnly ? .eye : trust == .act ? .shield : .bolt, title: trust.label, subtitle: trust.note, trailing: trust == browser.trust ? .check(true) : .none)
                if trust != browser.trust, allowed(.trust(trust), browser) {
                    Button { apply(.trust(trust)) } label: { row }.buttonStyle(RowButtonStyle())
                } else {
                    row.opacity(trust == browser.trust || passkey || trust < browser.trust ? 1 : 0.5)
                }
            }
            FootNote(passkey ? "Raising the level asks for your passkey. Each change is shown on the computer."
                             : "Raising the level needs your passkey, which this app cannot use yet. Do that on \(store.computer.name). Each change is shown there.")
                .padding(.top, 18)
            SectionLabel(title: "Sites").padding(.top, 16)
            Card {
                Button { sites = .blocked } label: { ListRow(icon: .cancelCircle, title: "Blocked sites", value: "\(browser.blocked.count)") }
                    .buttonStyle(RowButtonStyle())
                RowDivider()
                Button { sites = .allowed } label: { ListRow(icon: .check, title: "Only these sites", value: browser.allowed.isEmpty ? "Any site" : "\(browser.allowed.count)") }
                    .buttonStyle(RowButtonStyle())
            }
            if !browser.activity.isEmpty {
                SectionLabel(title: "Recent activity").padding(.top, 18)
                RowGroup(Array(browser.activity.enumerated()), id: \.offset) { _, step in
                    ListRow(icon: IconName(rawValue: step.icon) ?? .file, title: step.text, value: step.time, trailing: .none)
                }
            }
        }
    }

    private func sitesSheet(_ kind: Sites) -> some View {
        SitesSheet(
            title: kind == .blocked ? "Blocked sites" : "Only these sites",
            sites: kind == .blocked ? browser?.blocked ?? [] : browser?.allowed ?? [],
            note: kind == .blocked
                ? (passkey ? "The Mono never opens these." : "The Mono never opens these. Unblocking one needs your passkey, on \(store.computer.name).")
                : (browser?.allowed.isEmpty != false ? "Any site may be opened. Adding one here limits the Mono to it." : "The Mono opens only these."),
            canRemove: { site in browser.map { allowed(kind == .blocked ? .unblock(site) : .disallow(site), $0) } ?? false },
            remove: { apply(kind == .blocked ? .unblock($0) : .disallow($0)) },
            add: browser.flatMap { allowed(kind == .blocked ? .block("") : .allow(""), $0) ? { apply(kind == .blocked ? .block($0) : .allow($0)) } : nil },
            close: { sites = nil }
        )
    }

    private func apply(_ change: MonoBrowserChange) {
        guard let current = browser, allowed(change, current), let backend = store.monosBackend else { return }
        Task {
            do { browser = try await backend.change(change, browserOf: mono) } catch {
                store.toast = error.localizedDescription
                browser = nil
                reload += 1
            }
        }
    }
}

private struct SitesSheet: View {
    let title: String
    let sites: [String]
    let note: String
    let canRemove: (String) -> Bool
    let remove: (String) -> Void
    let add: ((String) -> Void)?
    let close: () -> Void
    @State private var text = ""

    var body: some View {
        SheetScaffold(title: title, onDone: close) {
            VStack(alignment: .leading, spacing: 14) {
                if !sites.isEmpty {
                    RowGroup(sites, id: \.self) { site in
                        HStack(spacing: 14) {
                            Icon(.globe)
                            Text(site).type(.row).lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading)
                            if canRemove(site) {
                                Button { remove(site) } label: { Icon(.close, size: 18).foregroundStyle(Tone.muted).frame(width: Metric.touch, height: Metric.touch) }
                                    .buttonStyle(PressableStyle())
                                    .accessibilityLabel("Remove \(site)")
                            }
                        }
                        .padding(.leading, 16)
                        .padding(.trailing, 4)
                        .frame(minHeight: 54)
                    }
                }
                if let add {
                    HStack(spacing: 10) {
                        TextField("example.com", text: $text)
                            .type(.body)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .keyboardType(.URL)
                            .padding(.horizontal, 16)
                            .frame(minHeight: 50)
                            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                        Button("Add") {
                            add(text.trimmingCharacters(in: .whitespaces))
                            text = ""
                        }
                        .buttonStyle(PillButtonStyle(height: 50, fillsWidth: false))
                        .disabled(text.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
                FootNote(note)
            }
        }
    }
}
