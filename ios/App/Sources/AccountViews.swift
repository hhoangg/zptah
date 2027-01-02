import SwiftUI
import UniformTypeIdentifiers
import ZptahUI

/// S21, S118 and S122 over the real server. Creating and recovering an account need a passkey this build cannot make,
/// so both open the web app, which does them.
struct SignInFlow: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.openURL) private var openURL
    @State private var showSettings = false

    var body: some View {
        Group {
            if let problem = model.signInProblem {
                SignInProblemScreen(
                    problems: [problem], busy: model.busy, back: { model.signInProblem = nil },
                    retry: { Task { await model.signIn() } }, recover: { web("/recover") }, createAccount: { web("/register") }
                )
            } else {
                SignInScreen(
                    busy: model.busy, signedOut: model.signedOut, lastAccount: model.prefs.lastHandle,
                    note: "Accounts are created and recovered in your browser, at \(host).",
                    notice: model.signInNotice,
                    signIn: { Task { await model.signIn() } }, createAccount: { web("/register") }, recover: { web("/recover") },
                    settings: { showSettings = true }
                )
            }
        }
        .sheet(isPresented: $showSettings) { SettingsView() }
    }

    private var host: String { URL(string: model.prefs.baseURL)?.host ?? model.prefs.baseURL }

    private func web(_ path: String) {
        if let url = URL(string: model.prefs.baseURL + path) { openURL(url) }
    }
}

/// S121 then S116, when the server asks for a new set of recovery codes. The codes live only here: not stored, not
/// logged, gone once they are acknowledged or the account is signed out.
struct RecoveryCodesFlow: View {
    @EnvironmentObject private var model: AppModel
    @State private var codes: [String] = []
    @State private var batch = 0
    @State private var busy = false
    @State private var problem: String?
    @State private var exporting = false

    var body: some View {
        if codes.isEmpty {
            NewCodesScreen(busy: busy, problem: problem, generate: generate, signOut: { Task { await model.signOut() } })
        } else {
            RecoveryCodesScreen(codes: codes, copy: copy, save: { exporting = true }, done: acknowledge)
                .fileExporter(isPresented: $exporting, document: TextFile(text: text), contentType: .plainText, defaultFilename: "zptah-recovery-codes") { _ in }
                .alert("Could not continue", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } })) {
                    Button("OK", role: .cancel) {}
                } message: { Text(problem ?? "") }
        }
    }

    private var text: String { codes.joined(separator: "\n") + "\n" }

    private func copy() {
        // This phone only, and the pasteboard forgets them after ten minutes.
        UIPasteboard.general.setItems([[UTType.plainText.identifier: text]], options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(600)])
    }

    private func generate() {
        busy = true; problem = nil
        Task {
            defer { busy = false }
            do {
                let made = try await model.api.regenerateRecoveryCodes()
                codes = made.codes
                batch = made.batch
            } catch let e as APIError where e.code == "fresh_required" {
                problem = "Sign out and sign in again, then try at once."
            } catch {
                problem = error.localizedDescription
            }
        }
    }

    private func acknowledge() {
        Task {
            do {
                try await model.api.acknowledgeRecoveryCodes(batch: batch)
                codes = []
                model.needsCodes = false
            } catch {
                problem = error.localizedDescription
            }
        }
    }
}

private struct TextFile: FileDocument {
    static var readableContentTypes: [UTType] { [.plainText] }
    var text: String
    init(text: String) { self.text = text }
    init(configuration: ReadConfiguration) throws { text = String(decoding: configuration.file.regularFileContents ?? Data(), as: UTF8.self) }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: Data(text.utf8)) }
}
