import SwiftUI
import UIKit

/// The value box of the form. A plain secure field would let iOS offer to save a new password to the keychain, next
/// to the username field; this one says it is a one-time code, and keeps correction and predictive text off.
struct SecretField: View {
    let label: String
    @Binding var secret: VaultSecret
    var hint: String?
    var error: String?
    @State private var typing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(label).type(.metaMedium, Tone.soft)
            SecretTextField(secret: $secret, typing: $typing, label: label)
                .frame(height: 50)
                .padding(.horizontal, 16)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous)
                    .strokeBorder(error != nil ? Tone.danger : typing ? Tone.accent : Tone.border, lineWidth: 1))
            if let error {
                Text(error).type(.meta, Tone.danger)
            } else if let hint {
                Text(hint).type(.meta, Tone.muted)
            }
        }
    }
}

struct SecretTextField: UIViewRepresentable {
    @Binding var secret: VaultSecret
    @Binding var typing: Bool
    let label: String
    @Environment(\.isEnabled) private var isEnabled

    /// Everything that keeps the typed text out of the keyboard's memory and the password keychain.
    static func harden(_ field: UITextField) {
        field.isSecureTextEntry = true
        field.textContentType = .oneTimeCode
        field.autocorrectionType = .no
        field.spellCheckingType = .no
        field.autocapitalizationType = .none
        field.smartDashesType = .no
        field.smartQuotesType = .no
        field.smartInsertDeleteType = .no
        field.inlinePredictionType = .no
    }

    func makeUIView(context: Context) -> UITextField {
        let field = UITextField()
        Self.harden(field)
        field.font = .preferredFont(forTextStyle: .body)
        field.adjustsFontForContentSizeCategory = true
        field.textColor = UIColor(Tone.text)
        field.tintColor = UIColor(Tone.accent)
        field.accessibilityLabel = label
        field.delegate = context.coordinator
        field.addTarget(context.coordinator, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }

    func updateUIView(_ field: UITextField, context: Context) {
        context.coordinator.parent = self
        // Cleared from outside: the box empties too.
        if field.text != secret.reveal() { field.text = secret.reveal() }
        field.isEnabled = isEnabled
        field.textColor = UIColor(isEnabled ? Tone.text : Tone.muted)
    }

    static func dismantleUIView(_ field: UITextField, coordinator: Coordinator) { field.text = "" }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: SecretTextField
        init(_ parent: SecretTextField) { self.parent = parent }
        @objc func changed(_ field: UITextField) { parent.secret = VaultSecret(field.text ?? "") }
        func textFieldDidBeginEditing(_ field: UITextField) { parent.typing = true }
        func textFieldDidEndEditing(_ field: UITextField) { parent.typing = false }
        func textFieldShouldReturn(_ field: UITextField) -> Bool { field.resignFirstResponder() }
        /// A secure field empties itself on the first key after getting focus back; keep what is there. Setting the text
        /// sends the cursor to the end, so it is put back after what was typed: a correction in the middle stays there.
        func textField(_ field: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
            guard field.isSecureTextEntry, let text = field.text, let swiftRange = Range(range, in: text) else { return true }
            field.text = text.replacingCharacters(in: swiftRange, with: string)
            if let cursor = field.position(from: field.beginningOfDocument, offset: range.location + string.utf16.count) {
                field.selectedTextRange = field.textRange(from: cursor, to: cursor)
            }
            field.sendActions(for: .editingChanged)
            return false
        }
    }
}
