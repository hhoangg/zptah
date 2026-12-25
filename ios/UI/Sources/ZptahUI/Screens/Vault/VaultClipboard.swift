import UIKit
import UniformTypeIdentifiers

/// How a vault value reaches the clipboard: this device only (no Universal Clipboard), gone after 30 seconds.
enum VaultClipboard {
    static let lifetime: TimeInterval = 30

    static func options(now: Date) -> [UIPasteboard.OptionsKey: Any] {
        [.localOnly: true, .expirationDate: now.addingTimeInterval(lifetime)]
    }

    static func copy(_ secret: VaultSecret, to pasteboard: UIPasteboard = .general, now: Date = Date()) {
        pasteboard.setItems([[UTType.plainText.identifier: secret.reveal()]], options: options(now: now))
    }
}
