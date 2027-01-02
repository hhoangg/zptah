import Foundation
import ZptahUI

extension Wire {
    /// The reply of `vault.list`. An entry carries no value; a field that would be one is not read.
    public static func vaultEntries(_ json: Object) -> [VaultEntry] {
        objects(json["entries"]).compactMap { item in
            guard let id = string(item["id"]), let name = string(item["name"]) else { return nil }
            return VaultEntry(id: id, name: name, origin: string(item["origin"]) ?? "", username: string(item["username"]) ?? "", note: string(item["note"]) ?? "")
        }
    }

    /// `vault.add`: what is empty is left out.
    public static func vaultAddParams(_ draft: VaultDraft) -> Object {
        var params: Object = ["name": trimmed(draft.name), "value": draft.value.reveal()]
        for (key, text) in [("origin", draft.origin), ("username", draft.username), ("note", draft.note)] where !trimmed(text).isEmpty {
            params[key] = trimmed(text)
        }
        return params
    }

    /// `vault.update` without a passkey ticket: only the fields that do not need one. An empty one clears it.
    /// `nil` when there is a new value or site, which the computer takes only with a ticket.
    public static func vaultUpdateParams(_ entry: VaultEntry, _ draft: VaultDraft) -> Object? {
        guard !draft.needsPasskey(over: entry) else { return nil }
        var params: Object = ["name": entry.id]
        if trimmed(draft.name) != entry.name { params["newName"] = trimmed(draft.name) }
        if trimmed(draft.username) != entry.username { params["username"] = trimmed(draft.username) }
        if trimmed(draft.note) != entry.note { params["note"] = trimmed(draft.note) }
        return params
    }

    private static func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
}
