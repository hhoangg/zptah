import Foundation
import ZptahUI
import ZptahWire

/// The vault over the real link. Revealing, removing and a changed value or site need a passkey ticket, which needs
/// the Associated Domains entitlement of the paid Apple account: the app has no way to get one, does not send those
/// calls, and the pages say so. Nothing here logs or keeps a value.
extension LinkBackend: VaultBackend {
    var canUsePasskeyForVault: Bool { false }

    func vaultEntries() async throws -> [VaultEntry] {
        Wire.vaultEntries(try await vaultCall("vault.list", [:], fallback: .unreadable))
    }

    func addVaultEntry(_ draft: VaultDraft) async throws {
        _ = try await vaultCall("vault.add", Wire.vaultAddParams(draft), fallback: .notSaved)
    }

    func updateVaultEntry(_ entry: VaultEntry, to draft: VaultDraft) async throws {
        guard let params = Wire.vaultUpdateParams(entry, draft) else { throw VaultError(.passkeyCancelled) }
        _ = try await vaultCall("vault.update", params, fallback: .notSaved)
    }

    func revealVaultEntry(_ entry: VaultEntry) async throws -> VaultSecret {
        throw VaultError(.passkeyCancelled)
    }

    func removeVaultEntry(_ entry: VaultEntry) async throws {
        throw VaultError(.passkeyCancelled)
    }

    /// A refusal becomes one of the app's own words. A call that was never sent reads as offline; a change whose answer
    /// was lost may have arrived. The computer's text is only matched.
    private func vaultCall(_ method: String, _ params: [String: Any], fallback: VaultFailure) async throws -> [String: Any] {
        do {
            return try await model.request(method, params)
        } catch LinkError.Desktop(let message, let code, _) where code == "timeout" || message == CommandIds.notAnsweredYet || message.hasPrefix("Desktop is still working") {
            throw VaultError(method == "vault.list" ? .offline : .maybeSaved)
        } catch LinkError.Desktop(let message, let code, _) {
            throw VaultError(.from(code: code ?? "", message: message, fallback: fallback))
        } catch LinkError.SessionEnded {
            throw VaultError(method == "vault.list" ? .offline : .maybeSaved)
        } catch {
            throw VaultError(.offline)
        }
    }
}
